use crate::{
    brother::{Brother, Info},
    discovery,
};
use rusqlite::{Connection, params};
use std::{net::Ipv4Addr, process::Command};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Debug)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub host: Ipv4Addr,
}

fn db() -> Result<Connection> {
    let db = Connection::open(crate::data_dir()?.join("devices.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS devices(id TEXT PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);")?;
    Ok(db)
}

fn remember(db: &Connection, host: Ipv4Addr, info: Info) -> Result<Device> {
    let id = info
        .machine_id
        .filter(|id| !id.is_empty())
        .ok_or("Machine did not report a stable ID")?;
    db.execute("INSERT INTO devices VALUES (?1,?2,?3) ON CONFLICT(id) DO UPDATE SET name=excluded.name,host=excluded.host",
        params![id,info.name,host.to_string()])?;
    Ok(Device {
        id,
        name: info.name,
        host,
    })
}

pub fn list() -> Result<Vec<Device>> {
    let db = db()?;
    let mut stmt = db.prepare("SELECT id,name,host FROM devices ORDER BY name,id")?;
    let mut rows = stmt.query([])?;
    let mut devices = vec![];
    while let Some(r) = rows.next()? {
        devices.push(Device {
            id: r.get(0)?,
            name: r.get(1)?,
            host: r.get::<_, String>(2)?.parse()?,
        });
    }
    Ok(devices)
}

pub fn verify(host: Ipv4Addr) -> Result<Device> {
    remember(&db()?, host, Brother::new(host)?.info()?)
}

pub fn selected() -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(db()?
        .query_row("SELECT value FROM settings WHERE key='selected'", [], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn select(id: &str) -> Result<()> {
    db()?.execute("INSERT INTO settings VALUES('selected',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[id])?;
    Ok(())
}

pub fn forget(id: &str) -> Result<()> {
    let mut db = db()?;
    let tx = db.transaction()?;
    tx.execute("DELETE FROM devices WHERE id=?1", [id])?;
    tx.execute(
        "DELETE FROM settings WHERE key='selected' AND value=?1",
        [id],
    )?;
    tx.commit()?;
    Ok(())
}

fn local_networks() -> Result<Vec<String>> {
    let output = Command::new("ip")
        .args(["-j", "-4", "route", "show", "scope", "link"])
        .output()?;
    if !output.status.success() {
        return Err("Unable to read local IPv4 routes".into());
    }
    let routes: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout)?;
    let mut nets = vec![];
    for r in routes {
        let Some(dst) = r["dst"].as_str() else {
            continue;
        };
        if let Some((addr, "24")) = dst.split_once('/')
            && addr.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_private())
            && !nets.iter().any(|n| n == dst)
        {
            nets.push(dst.to_owned());
        }
    }
    Ok(nets)
}

pub fn discover_local() -> Result<usize> {
    let networks = local_networks()?;
    if networks.is_empty() {
        return Err("No private /24 route found; enter a machine IP manually".into());
    }
    let db = db()?;
    let mut found = std::collections::HashSet::new();
    for net in networks {
        for (host, info) in discovery::discover(&net)? {
            if info.machine_id.as_ref().is_some_and(|id| !id.is_empty()) {
                found.insert(remember(&db, host, info)?.id);
            }
        }
    }
    // A registered machine may need the full diagnostic timeout and retries.
    // Keep saved identities even when the device is temporarily unreachable.
    for device in list()? {
        if !found.contains(&device.id)
            && let Ok(info) = Brother::new(device.host).and_then(|m| m.info())
            && info.machine_id.as_deref() == Some(device.id.as_str())
        {
            found.insert(remember(&db, device.host, info)?.id);
        }
    }
    Ok(found.len())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_updates_address() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,host TEXT)")
            .unwrap();
        let info = || {
            serde_json::from_str::<Info>(r#"{"model":56,"machine-id":"abc","name":"Brother","version":"1.73","apis":{"pedxml":{"version":1}},"features":{"embwidth":1600,"embheight":2600,"postsize":3000000}}"#).unwrap()
        };
        remember(&db, "10.42.1.24".parse().unwrap(), info()).unwrap();
        remember(&db, "10.42.1.25".parse().unwrap(), info()).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM devices", [], |r| r.get::<_, i32>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            db.query_row("SELECT host FROM devices", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "10.42.1.25"
        );
    }
}
