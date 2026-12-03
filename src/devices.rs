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
    pub firmware: String,
    pub width: u32,
    pub height: u32,
    pub model: u32,
    pub timing: Option<crate::timing::Timing>,
}

impl Device {
    pub fn profile(&self) -> crate::hoops::Profile {
        crate::hoops::Profile::detected(self.model, self.width, self.height)
    }
}
fn db() -> Result<Connection> {
    let mut db = Connection::open(crate::data_dir()?.join("devices.sqlite3"))?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS devices(id TEXT PRIMARY KEY, name TEXT NOT NULL, host TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);")?;
    for (column, definition) in [
        ("firmware", "TEXT NOT NULL DEFAULT ''"),
        ("model", "INTEGER NOT NULL DEFAULT 0"),
        ("width", "INTEGER NOT NULL DEFAULT 0"),
        ("height", "INTEGER NOT NULL DEFAULT 0"),
        ("speed_ppm", "INTEGER NOT NULL DEFAULT 0"),
        ("change_seconds", "INTEGER NOT NULL DEFAULT 30"),
    ] {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('devices') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )?;
        if !exists {
            tx.execute_batch(&format!(
                "ALTER TABLE devices ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    tx.execute_batch("CREATE TABLE IF NOT EXISTS active_devices(id TEXT PRIMARY KEY);
        INSERT OR IGNORE INTO active_devices SELECT value FROM settings WHERE key='selected' AND NOT EXISTS(SELECT 1 FROM settings WHERE key='active_initialized');
        INSERT OR IGNORE INTO settings VALUES('active_initialized','1');")?;
    tx.commit()?;
    Ok(db)
}

fn remember(db: &Connection, host: Ipv4Addr, info: Info) -> Result<Device> {
    let id = info
        .machine_id
        .filter(|id| !id.is_empty())
        .ok_or("Machine did not report a stable ID")?;
    db.execute("INSERT INTO devices(id,name,host,firmware,width,height,model) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET name=excluded.name,host=excluded.host,firmware=excluded.firmware,width=excluded.width,height=excluded.height,model=excluded.model",
        params![id,info.name,host.to_string(),info.version,info.features.embwidth,info.features.embheight,info.model])?;
    Ok(Device {
        id: id.clone(),
        name: info.name,
        host,
        firmware: info.version,
        width: info.features.embwidth,
        height: info.features.embheight,
        model: info.model,
        timing: read_timing(db, &id)?,
    })
}

pub fn list() -> Result<Vec<Device>> {
    let db = db()?;
    let mut stmt =
        db.prepare("SELECT id,name,host,firmware,width,height,speed_ppm,change_seconds,model FROM devices ORDER BY name,id")?;
    let mut rows = stmt.query([])?;
    let mut devices = vec![];
    while let Some(r) = rows.next()? {
        devices.push(Device {
            id: r.get(0)?,
            name: r.get(1)?,
            host: r.get::<_, String>(2)?.parse()?,
            firmware: r.get(3)?,
            width: r.get(4)?,
            height: r.get(5)?,
            model: r.get(8)?,
            timing: timing(r.get(6)?, r.get(7)?),
        });
    }
    Ok(devices)
}

fn timing(ppm: u32, change_seconds: u32) -> Option<crate::timing::Timing> {
    (ppm > 0).then_some(crate::timing::Timing {
        ppm,
        change_seconds,
    })
}
fn read_timing(db: &Connection, id: &str) -> Result<Option<crate::timing::Timing>> {
    Ok(db.query_row(
        "SELECT speed_ppm,change_seconds FROM devices WHERE id=?1",
        [id],
        |r| Ok(timing(r.get(0)?, r.get(1)?)),
    )?)
}
pub(crate) fn set_timing(id: &str, profile: Option<crate::timing::Timing>) -> Result<()> {
    let (ppm, change) = profile.map_or((0, 30), |p| (p.ppm, p.change_seconds));
    if ppm > 5000 || change > 3600 {
        return Err("Invalid timing settings".into());
    }
    if db()?.execute(
        "UPDATE devices SET speed_ppm=?1,change_seconds=?2 WHERE id=?3",
        params![ppm, change, id],
    )? != 1
    {
        return Err("Machine is no longer registered".into());
    }
    Ok(())
}

pub fn verify(host: Ipv4Addr) -> Result<Device> {
    remember(&db()?, host, Brother::new(host)?.info()?)
}

// Check the saved identity before updating its metadata. A reassigned IP is
// not silently accepted as the previously selected machine.
pub fn recheck(device: &Device) -> Result<Device> {
    let info = Brother::new(device.host)?.info()?;
    if info.machine_id.as_deref() != Some(device.id.as_str()) {
        return Err("Machine identity changed; search again".into());
    }
    remember(&db()?, device.host, info)
}

pub(crate) struct DeviceStatus {
    pub device: Device,
    pub storage: Option<crate::brother::DataPath>,
}

fn matching_info(id: &str, info: &Info) -> bool {
    info.machine_id.as_deref() == Some(id)
}

// Poll the registered address first, then already-known LAN neighbours.
// A different address is accepted only for the exact registered identity.
pub(crate) fn poll(device: &Device, recover: bool) -> Result<DeviceStatus> {
    let direct = Brother::new(device.host)?.probe();
    let (host, info) = match direct {
        Ok(info) if matching_info(&device.id, &info) => (device.host, info),
        _ if recover => {
            let hosts = discovery::nearby_hosts(&local_networks().unwrap_or_default())
                .into_iter()
                .filter(|ip| *ip != device.host)
                .take(32)
                .collect::<Vec<_>>();
            let mut found = discovery::sweep(&hosts, |ip| {
                discovery::probe(ip).filter(|info| matching_info(&device.id, info))
            });
            if found.len() != 1 {
                return Err("Machine unavailable at its registered address".into());
            }
            found.pop().unwrap()
        }
        _ => return Err("Machine unavailable at its registered address".into()),
    };
    // Do not recreate forgotten devices or overwrite a newer address.
    let db = db()?;
    if db.execute(
        "UPDATE devices SET name=?1,host=?2,firmware=?3,width=?4,height=?5,model=?8 WHERE id=?6 AND host=?7",
        params![
            info.name,
            host.to_string(),
            info.version,
            info.features.embwidth,
            info.features.embheight,
            device.id,
            device.host.to_string(),info.model
        ],
    )? != 1
    {
        return Err("Machine registration changed during the check".into());
    }
    let device = Device {
        id: device.id.clone(),
        name: info.name,
        host,
        firmware: info.version,
        width: info.features.embwidth,
        height: info.features.embheight,
        model: info.model,
        timing: read_timing(&db, &device.id)?,
    };
    let storage = Brother::new(host)?.probe_storage(&device.id).ok().flatten();
    Ok(DeviceStatus { device, storage })
}

pub fn selected() -> Result<Option<String>> {
    use rusqlite::OptionalExtension;
    Ok(db()?
        .query_row("SELECT value FROM settings WHERE key='selected'", [], |r| {
            r.get(0)
        })
        .optional()?)
}

pub fn active() -> Result<Vec<String>> {
    let db = db()?;
    let mut stmt = db.prepare("SELECT id FROM active_devices ORDER BY id")?;
    Ok(stmt
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?)
}

fn select_on(db: &mut Connection, id: &str) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id=?1)",
        [id],
        |r| r.get(0),
    )?;
    if !exists {
        return Err("Unknown machine".into());
    }
    tx.execute("INSERT OR IGNORE INTO active_devices VALUES(?1)", [id])?;
    tx.execute("INSERT INTO settings VALUES('selected',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[id])?;
    tx.commit()?;
    Ok(())
}
pub fn select(id: &str) -> Result<()> {
    select_on(&mut db()?, id)
}

fn deactivate(tx: &rusqlite::Transaction<'_>, id: &str) -> Result<()> {
    tx.execute("DELETE FROM active_devices WHERE id=?1", [id])?;
    let changed = tx.execute(
        "DELETE FROM settings WHERE key='selected' AND value=?1",
        [id],
    )?;
    if changed > 0 {
        tx.execute(
            "INSERT INTO settings SELECT 'selected',id FROM active_devices ORDER BY id LIMIT 1",
            [],
        )?;
    }
    Ok(())
}
fn disconnect_on(db: &mut Connection, id: &str) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    deactivate(&tx, id)?;
    tx.commit()?;
    Ok(())
}
pub fn disconnect(id: &str) -> Result<()> {
    disconnect_on(&mut db()?, id)
}
pub fn forget(id: &str) -> Result<()> {
    let mut db = db()?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    deactivate(&tx, id)?;
    tx.execute("DELETE FROM devices WHERE id=?1", [id])?;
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

pub fn scan_local() -> Result<Vec<Device>> {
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
    Ok(list()?
        .into_iter()
        .filter(|d| found.contains(&d.id))
        .collect())
}
pub fn discover_local() -> Result<usize> {
    Ok(scan_local()?.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiple_active_machines_keep_independent_selection() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY); CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL); CREATE TABLE active_devices(id TEXT PRIMARY KEY); INSERT INTO devices VALUES('a'),('b');").unwrap();
        select_on(&mut db, "a").unwrap();
        select_on(&mut db, "b").unwrap();
        select_on(&mut db, "a").unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM active_devices", [], |r| r
                .get::<_, u32>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            db.query_row("SELECT value FROM settings WHERE key='selected'", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "a"
        );
        disconnect_on(&mut db, "a").unwrap();
        assert_eq!(
            db.query_row("SELECT value FROM settings WHERE key='selected'", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "b"
        );
        disconnect_on(&mut db, "b").unwrap();
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM settings WHERE key='selected'",
                [],
                |r| r.get::<_, u32>(0)
            )
            .unwrap(),
            0
        );
        assert!(select_on(&mut db, "missing").is_err());
    }
    #[test]
    fn recovery_requires_exact_identity() {
        let info=serde_json::from_str::<Info>(r#"{"model":56,"machine-id":"abc","name":"Brother","version":"1.73","apis":{"pedxml":{"version":1}},"features":{"embwidth":1600,"embheight":2600,"postsize":3000000}}"#).unwrap();
        assert!(matching_info("abc", &info));
        assert!(!matching_info("other", &info));
    }
    #[test]
    fn identity_updates_address() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,host TEXT,firmware TEXT,width INTEGER,height INTEGER,model INTEGER DEFAULT 0,speed_ppm INTEGER DEFAULT 0,change_seconds INTEGER DEFAULT 30)")
            .unwrap();
        let info = || {
            serde_json::from_str::<Info>(r#"{"model":56,"machine-id":"abc","name":"Brother","version":"1.73","apis":{"pedxml":{"version":1}},"features":{"embwidth":1600,"embheight":2600,"postsize":3000000}}"#).unwrap()
        };
        let device = remember(&db, "10.42.1.24".parse().unwrap(), info()).unwrap();
        assert_eq!(device.profile(), crate::hoops::Profile::Bp1530l);
        assert_eq!(
            db.query_row("SELECT model FROM devices WHERE id='abc'", [], |r| r
                .get::<_, u32>(0))
                .unwrap(),
            56
        );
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
