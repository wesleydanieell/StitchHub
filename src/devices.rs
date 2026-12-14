use crate::{
    brother::{Brother, Info},
    discovery,
};
use rusqlite::{Connection, params};
use std::{
    net::Ipv4Addr,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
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

fn current_registration(device: &Device) -> Result<Device> {
    list()?
        .into_iter()
        .find(|d| d.id == device.id)
        .ok_or_else(|| "Machine is no longer registered".into())
}

// Explicit verification can recover a changed IP without registering a
// different machine or opening a PEDXML session.
pub fn recheck(device: &Device) -> Result<Device> {
    let device = current_registration(device)?;
    let (host, info) = locate(&device, true)?;
    update_address(&db()?, &device, host, info)
}

pub(crate) struct DeviceStatus {
    pub device: Device,
    pub storage: Option<crate::brother::DataPath>,
}

fn matching_info(id: &str, info: &Info) -> bool {
    info.machine_id.as_deref() == Some(id)
}

fn resolve_address(
    device: &Device,
    direct: Result<Info>,
    recover: impl FnOnce() -> Vec<(Ipv4Addr, Info)>,
) -> Result<(Ipv4Addr, Info)> {
    let mismatch = match direct {
        Ok(info) if matching_info(&device.id, &info) => return Ok((device.host, info)),
        Ok(_) => true,
        Err(_) => false,
    };
    let mut matches = recover()
        .into_iter()
        .filter(|(host, info)| *host != device.host && matching_info(&device.id, info))
        .collect::<Vec<_>>();
    matches.sort_by_key(|(host, _)| *host);
    matches.dedup_by_key(|(host, _)| *host);
    match matches.len() {
        1 => Ok(matches.pop().unwrap()),
        0 if mismatch => {
            Err("O IP cadastrado pertence a outra máquina. Procure na rede novamente.".into())
        }
        0 => Err("Máquina indisponível. Verifique a rede ou procure na rede novamente.".into()),
        _ => {
            Err("A identidade da máquina apareceu em vários endereços. Reconexão cancelada.".into())
        }
    }
}

fn locate(device: &Device, recover: bool) -> Result<(Ipv4Addr, Info)> {
    let direct = Brother::new(device.host)?.probe();
    resolve_address(device, direct, || {
        if !recover {
            return vec![];
        }
        let mut hosts = discovery::nearby_hosts(&local_networks().unwrap_or_default());
        hosts.retain(|ip| *ip != device.host);
        // Prefer the old LAN, then other directly connected private networks.
        hosts.sort_by_key(|ip| (ip.octets()[..3] != device.host.octets()[..3], *ip));
        hosts.truncate(32);
        discovery::sweep(&hosts, |ip| {
            discovery::probe(ip).filter(|info| matching_info(&device.id, info))
        })
    })
}

fn update_address(db: &Connection, device: &Device, host: Ipv4Addr, info: Info) -> Result<Device> {
    if !matching_info(&device.id, &info) {
        return Err("Machine identity changed".into());
    }
    // Do not recreate forgotten devices or overwrite a newer address.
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
    Ok(Device {
        id: device.id.clone(),
        name: info.name,
        host,
        firmware: info.version,
        width: info.features.embwidth,
        height: info.features.embheight,
        model: info.model,
        timing: read_timing(db, &device.id)?,
    })
}

pub(crate) fn poll(device: &Device, recover: bool, storage: bool) -> Result<DeviceStatus> {
    let device = current_registration(device)?;
    let (host, info) = locate(&device, recover)?;
    let device = update_address(&db()?, &device, host, info)?;
    let storage = if storage {
        Brother::new(host)?.probe_storage(&device.id).ok().flatten()
    } else {
        None
    };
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
    #[cfg(unix)]
    let output = std::process::Command::new("ip")
        .args(["-j", "-4", "route", "show", "scope", "link"])
        .output()?;
    #[cfg(windows)]
    let output = crate::platform::powershell_command()?
        .args([
            "-NoProfile", "-NonInteractive", "-Command",
            "Get-NetRoute -AddressFamily IPv4 -NextHop 0.0.0.0 -ErrorAction Stop | Select-Object -ExpandProperty DestinationPrefix",
        ])
        .output()?;
    if !output.status.success() {
        return Err("Unable to read local IPv4 routes".into());
    }
    #[cfg(unix)]
    let routes = serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout)?
        .into_iter()
        .filter_map(|route| route["dst"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    #[cfg(windows)]
    let routes = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| line.trim().to_owned())
        .collect::<Vec<_>>();
    let mut nets = vec![];
    for dst in routes {
        let dst = dst.as_str();
        if let Some((addr, "24")) = dst.split_once('/')
            && addr.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_private())
            && !nets.iter().any(|n| n == dst)
        {
            nets.push(dst.to_owned());
        }
    }
    Ok(nets)
}

pub(crate) struct ScanResult {
    pub found: Vec<Device>,
    pub ambiguous: usize,
}

// Group all observations before changing registrations. Never choose a
// destination arbitrarily when the same ID is returned at distinct IPs.
fn unique_observations(observations: Vec<(Ipv4Addr, Info)>) -> (Vec<(Ipv4Addr, Info)>, usize) {
    let mut groups = std::collections::BTreeMap::<String, Vec<(Ipv4Addr, Info)>>::new();
    for (host, info) in observations {
        if let Some(id) = info.machine_id.as_ref().filter(|id| !id.is_empty()) {
            groups.entry(id.clone()).or_default().push((host, info));
        }
    }
    let mut found = vec![];
    let mut ambiguous = 0;
    for mut candidates in groups.into_values() {
        candidates.sort_by_key(|(host, _)| *host);
        candidates.dedup_by_key(|(host, _)| *host);
        if candidates.len() == 1 {
            found.push(candidates.pop().unwrap());
        } else {
            ambiguous += 1;
        }
    }
    (found, ambiguous)
}

#[derive(Default)]
pub(crate) struct ScanProgress {
    pub total: AtomicUsize,
    pub checked: AtomicUsize,
    pub replies: AtomicUsize,
    pub cancelled: AtomicBool,
}

fn scan_hosts(networks: &[String], saved: &[Device], nearby: &[Ipv4Addr]) -> Result<Vec<Ipv4Addr>> {
    let mut hosts = saved.iter().map(|d| d.host).collect::<Vec<_>>();
    for net in networks {
        hosts.extend(discovery::addresses(net)?);
    }
    hosts.sort_unstable();
    hosts.dedup();
    hosts.sort_by_key(|ip| {
        (
            !saved.iter().any(|d| d.host == *ip),
            !nearby.contains(ip),
            *ip,
        )
    });
    Ok(hosts)
}

pub fn scan_local(progress: &ScanProgress) -> Result<Option<ScanResult>> {
    let networks = local_networks()?;
    let saved = list()?;
    if networks.is_empty() && saved.is_empty() {
        return Err(
            "Nenhuma rede IPv4 privada /24 encontrada. Informe o IP da máquina manualmente.".into(),
        );
    }
    let nearby = discovery::nearby_hosts(&networks);
    let hosts = scan_hosts(&networks, &saved, &nearby)?;
    progress.total.store(hosts.len(), Ordering::Relaxed);
    let observations = discovery::sweep(&hosts, |ip| {
        if progress.cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let info = discovery::probe(ip);
        if info.is_some() {
            progress.replies.fetch_add(1, Ordering::Relaxed);
        }
        progress.checked.fetch_add(1, Ordering::Relaxed);
        info
    });
    if progress.cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let (observations, ambiguous) = unique_observations(observations);
    let mut db = db()?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let found = observations
        .into_iter()
        .map(|(host, info)| remember(&tx, host, info))
        .collect::<Result<Vec<_>>>()?;
    if progress.cancelled.load(Ordering::Relaxed) {
        return Ok(None);
    }
    tx.commit()?;
    Ok(Some(ScanResult { found, ambiguous }))
}
pub fn discover_local() -> Result<usize> {
    let scan = scan_local(&ScanProgress::default())?.ok_or("Discovery cancelled")?;
    if scan.ambiguous > 0 {
        eprintln!("{} ambiguous machine identities skipped", scan.ambiguous);
    }
    Ok(scan.found.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scan_prioritizes_saved_and_neighbours_without_duplicate_probes() {
        let db = registry();
        let host = "10.42.1.24".parse().unwrap();
        let saved = remember(&db, host, info("mock")).unwrap();
        let nearby = "10.42.1.30".parse().unwrap();
        let hosts = scan_hosts(
            &["10.42.1.0/24".into(), "10.42.1.0/24".into()],
            &[saved],
            &[nearby],
        )
        .unwrap();
        assert_eq!(hosts.len(), 254);
        assert_eq!(hosts[..2], [host, nearby]);
    }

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
    fn info(id: &str) -> Info {
        serde_json::from_value(serde_json::json!({
            "model":56,"machine-id":id,"name":"Brother","version":"1.73",
            "apis":{"pedxml":{"version":1}},
            "features":{"embwidth":1600,"embheight":2600,"postsize":3000000}
        }))
        .unwrap()
    }
    fn registry() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT,host TEXT,firmware TEXT,width INTEGER,height INTEGER,model INTEGER DEFAULT 0,speed_ppm INTEGER DEFAULT 0,change_seconds INTEGER DEFAULT 30)").unwrap();
        db
    }
    #[test]
    fn reconnect_is_identity_safe_and_does_not_overwrite_newer_registration() {
        let db = registry();
        let a = "10.42.1.24".parse().unwrap();
        let b = "10.42.1.25".parse().unwrap();
        let c = "10.42.1.26".parse().unwrap();
        let device = remember(&db, a, info("abc")).unwrap();
        let (host, found) =
            resolve_address(&device, Ok(info("abc")), || panic!("unnecessary search")).unwrap();
        assert_eq!(host, a);
        assert!(matching_info("abc", &found));
        assert!(resolve_address(&device, Ok(info("other")), Vec::new).is_err());
        assert!(
            resolve_address(&device, Err("offline".into()), || vec![
                (b, info("abc")),
                (c, info("abc"))
            ])
            .is_err()
        );
        let (host, found) = resolve_address(&device, Ok(info("other")), || {
            vec![(b, info("abc")), (c, info("different"))]
        })
        .unwrap();
        assert_eq!(host, b);
        db.execute("UPDATE devices SET speed_ppm=700 WHERE id='abc'", [])
            .unwrap();
        let updated = update_address(&db, &device, host, found).unwrap();
        assert_eq!(updated.host, b);
        assert_eq!(updated.timing.unwrap().ppm, 700);
        assert!(update_address(&db, &device, c, info("abc")).is_err());
        db.execute("DELETE FROM devices WHERE id='abc'", [])
            .unwrap();
        assert!(update_address(&db, &updated, c, info("abc")).is_err());
    }
    #[test]
    fn discovery_skips_ambiguous_identities_but_keeps_other_machines() {
        let a = "10.42.1.24".parse().unwrap();
        let b = "10.42.1.25".parse().unwrap();
        let c = "10.42.1.26".parse().unwrap();
        let (found, ambiguous) = unique_observations(vec![
            (a, info("duplicate")),
            (b, info("duplicate")),
            (c, info("unique")),
            (c, info("unique")),
        ]);
        assert_eq!(ambiguous, 1);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, c);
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
