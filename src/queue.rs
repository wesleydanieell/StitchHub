use crate::brother::{Brother, Delivery, read_pes};
use rusqlite::{Connection, OptionalExtension, params};
use std::fs::{File, OpenOptions};
use std::net::Ipv4Addr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct JobView {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub timing: Option<crate::timing::Timing>,
    pub profile: crate::hoops::Profile,
    pub state: String,
    pub detail: String,
    pub preview: Option<String>,
    pub metadata: Option<(u32, u32, usize, usize)>,
}

pub fn views() -> Result<Vec<JobView>> {
    let path = crate::data_dir()?.join("queue.sqlite3");
    if !path.exists() {
        return Ok(Vec::new());
    }
    if let Ok(queue) = Queue::open() {
        drop(queue);
    }
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    let devices = crate::devices::list()?;
    let mut stmt = db.prepare(
        "SELECT id,name,host,state,pes,detail,machine_id FROM jobs WHERE state NOT IN ('confirmed','operator-confirmed') ORDER BY position,id",
    )?;
    let rows = stmt.query_map([], |r| {
        let pes: Vec<u8> = r.get(4)?;
        let design = crate::pec::decode(&pes).ok();
        let machine_id: String = r.get(6)?;
        let device = devices.iter().find(|d| d.id == machine_id);
        let timing = device.and_then(|d| d.timing);
        Ok(JobView {
            timing,
            profile: device.map_or(crate::hoops::Profile::Reference, |d| d.profile()),
            id: r.get(0)?,
            name: r.get(1)?,
            host: r.get(2)?,
            state: r.get(3)?,
            preview: design.as_ref().map(|d| d.svg()),
            metadata: design.as_ref().map(|d| {
                let (w, h) = d.checked_dimensions();
                (w, h, d.stitches, d.colors)
            }),
            detail: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

#[derive(Debug)]
pub(crate) struct Receipt {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub machine_id: String,
    pub state: String,
    pub detail: String,
    pub received_at: Option<i64>,
    pub bytes: i64,
}

pub(crate) fn history() -> Result<Vec<Receipt>> {
    let path = crate::data_dir()?.join("queue.sqlite3");
    if !path.exists() {
        return Ok(vec![]);
    }
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    read_history(&db)
}

fn read_history(db: &Connection) -> Result<Vec<Receipt>> {
    let mut stmt=db.prepare("SELECT id,name,host,machine_id,state,detail,received_at,length(pes) FROM jobs WHERE state IN ('confirmed','operator-confirmed') ORDER BY received_at DESC,id DESC")?;
    let rows = stmt.query_map([], |r| {
        Ok(Receipt {
            id: r.get(0)?,
            name: r.get(1)?,
            host: r.get(2)?,
            machine_id: r.get(3)?,
            state: r.get(4)?,
            detail: r.get(5)?,
            received_at: r.get(6)?,
            bytes: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

// Read the immutable queued payload, without opening the mutating queue or
// acquiring its transfer lock.
fn read_payload(id: i64) -> Result<Vec<u8>> {
    let db = Connection::open_with_flags(
        crate::data_dir()?.join("queue.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(db.query_row("SELECT pes FROM jobs WHERE id=?1", [id], |r| r.get(0))?)
}
pub(crate) fn read_design(id: i64) -> Result<crate::pec::Design> {
    crate::pec::decode(&read_payload(id)?)
}
pub(crate) fn read_simulation(id: i64) -> Result<crate::pec::Design> {
    crate::pec::decode_simulation(&read_payload(id)?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub completed: usize,
    pub total: usize,
    pub current: Option<(i64, String)>,
    pub last_confirmed: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchResult {
    pub completed: usize,
    pub total: usize,
    pub stopped: bool,
}

pub struct Queue {
    db: Connection,
    _lock: File,
}

struct Job {
    host: String,
    machine_id: String,
    name: String,
    pes: Vec<u8>,
}

impl Queue {
    pub fn open() -> Result<Self> {
        let root = crate::data_dir()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .open(root.join("queue.lock"))?;
        lock.try_lock()
            .map_err(|_| "Another StitchHub queue operation is running")?;
        let db = Connection::open(root.join("queue.sqlite3"))?;
        initialize(&db)?;
        Ok(Self { db, _lock: lock })
    }

    pub fn add(&self, host: Ipv4Addr, path: &Path) -> Result<i64> {
        let (name, pes) = read_pes(path)?;
        let machine_id = crate::devices::verify(host)?.id;
        insert(&self.db, &host.to_string(), &machine_id, &name, &pes)
    }

    pub fn add_batch(
        &mut self,
        host: Ipv4Addr,
        machine_id: &str,
        paths: &[std::path::PathBuf],
    ) -> Result<()> {
        let designs = paths
            .iter()
            .map(|p| read_pes(p))
            .collect::<Result<Vec<_>>>()?;
        Brother::new(host)?;
        if machine_id.is_empty() {
            return Err("Choose a verified machine".into());
        }
        let devices = crate::devices::list()?;
        let device = devices
            .iter()
            .find(|d| d.id == machine_id)
            .ok_or("Machine is no longer registered")?;
        for (name, pes) in &designs {
            crate::brother::checked_pes_dimensions(pes)
                .and_then(|(w, h)| check_area(w, h, Some(device)))
                .map_err(|e| format!("{name}: {e}"))?;
        }
        let tx = self.db.transaction()?;
        for (name, pes) in designs {
            insert(&tx, &host.to_string(), machine_id, &name, &pes)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove_many(&mut self, ids: &[i64]) -> Result<()> {
        let tx = self.db.transaction()?;
        for id in ids {
            if tx.execute(
                "DELETE FROM jobs WHERE id=?1 AND state IN ('pending','failed')",
                [id],
            )? != 1
            {
                return Err("Only pending or failed jobs can be removed; confirmed receipts remain in history".into());
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove(&mut self, id: i64) -> Result<()> {
        self.remove_many(&[id])
    }

    pub fn retarget(&mut self, ids: &[i64], host: Ipv4Addr, machine_id: &str) -> Result<()> {
        Brother::new(host)?;
        if ids.is_empty() || machine_id.is_empty() {
            return Err("Choose pending jobs and a registered machine".into());
        }
        let tx = self.db.transaction()?;
        for id in ids {
            if tx.execute(
                "UPDATE jobs SET host=?1,machine_id=?2 WHERE id=?3 AND state='pending'",
                params![host.to_string(), machine_id, id],
            )? != 1
            {
                return Err("Only pending jobs can change destination".into());
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn reorder(&mut self, ids: &[i64], direction: i32) -> Result<()> {
        self.reorder_pending(ids, |order| {
            if direction < 0 {
                for i in 1..order.len() {
                    if ids.contains(&order[i]) && !ids.contains(&order[i - 1]) {
                        order.swap(i, i - 1);
                    }
                }
            } else {
                for i in (0..order.len().saturating_sub(1)).rev() {
                    if ids.contains(&order[i]) && !ids.contains(&order[i + 1]) {
                        order.swap(i, i + 1);
                    }
                }
            }
            Ok(())
        })
    }

    pub fn reorder_relative(&mut self, ids: &[i64], target: i64, after: bool) -> Result<()> {
        self.reorder_pending(ids, |order| move_group(order, ids, target, after))
    }

    fn reorder_pending(
        &mut self,
        ids: &[i64],
        update: impl FnOnce(&mut Vec<i64>) -> Result<()>,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        let (positions, mut order): (Vec<i64>, Vec<i64>) = {
            let mut stmt = tx.prepare(
                "SELECT position,id FROM jobs WHERE state='pending' ORDER BY position,id",
            )?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows.into_iter().unzip()
        };
        if ids.iter().any(|id| !order.contains(id)) {
            return Err("Only pending jobs can be reordered".into());
        }
        if ids.is_empty() {
            return Err("Select pending jobs to reorder".into());
        }
        update(&mut order)?;
        for (position, id) in positions.into_iter().zip(order.iter()) {
            tx.execute(
                "UPDATE jobs SET position=?1 WHERE id=?2",
                params![position, id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn list(&self) -> Result<()> {
        let mut stmt = self.db.prepare(
            "SELECT id, host, name, length(pes), state, detail FROM jobs WHERE state NOT IN ('confirmed','operator-confirmed') ORDER BY position,id",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (id, host, name, size, state, detail): (i64, String, String, i64, String, String) = (
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            );
            println!("{id}\t{state}\t{host}\t{name}\t{size} bytes\t{detail}");
        }
        Ok(())
    }

    pub fn ensure_clear(&self) -> Result<()> {
        ensure_clear(&self.db)
    }

    pub fn preflight(&self, selection: Option<&[i64]>) -> Result<usize> {
        ensure_clear(&self.db)?;
        let devices = crate::devices::list()?;
        preflight(&self.db, selection, &devices)
    }

    pub fn run(&self, only: Option<i64>) -> Result<()> {
        let ids = only.map(|id| vec![id]);
        self.run_batch(ids.as_deref(), &AtomicBool::new(false), |_| {})?;
        Ok(())
    }

    pub fn run_batch(
        &self,
        selection: Option<&[i64]>,
        stop: &AtomicBool,
        progress: impl FnMut(Progress),
    ) -> Result<BatchResult> {
        // Refresh only pending jobs, retaining identity and historical destinations.
        let devices = crate::devices::list()?;
        ensure_clear(&self.db)?;
        preflight(&self.db, selection, &devices)?;
        refresh_pending_addresses(&self.db, devices.iter().map(|d| (d.id.as_str(), d.host)))?;
        run_batch(&self.db, selection, stop, progress, |job| {
            Brother::new(job.host.parse()?)?.send(&job.machine_id, &job.name, &job.pes)
        })
    }

    pub fn resolve(&self, id: i64, resolution: &str) -> Result<()> {
        resolve(&self.db, id, resolution)
    }
}

fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("PRAGMA synchronous=FULL;
        CREATE TABLE IF NOT EXISTS jobs (
            id INTEGER PRIMARY KEY, host TEXT NOT NULL, machine_id TEXT NOT NULL,
            name TEXT NOT NULL, pes BLOB NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('pending','sending','confirmed','acknowledged','uncertain','failed','operator-confirmed')),
            detail TEXT NOT NULL DEFAULT ''
        );
        UPDATE jobs SET state='uncertain', detail='Interrupted before delivery was recorded' WHERE state='sending';")?;
    let has_position: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jobs') WHERE name='position')",
        [],
        |r| r.get(0),
    )?;
    if !has_position {
        db.execute_batch("BEGIN; ALTER TABLE jobs ADD COLUMN position INTEGER NOT NULL DEFAULT 0; UPDATE jobs SET position=id; COMMIT;")?;
    }
    let has_received_at: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jobs') WHERE name='received_at')",
        [],
        |r| r.get(0),
    )?;
    if !has_received_at {
        db.execute("ALTER TABLE jobs ADD COLUMN received_at INTEGER", [])?;
    }
    Ok(())
}

fn check_area(width: u32, height: u32, device: Option<&crate::devices::Device>) -> Result<()> {
    if let Some(d) = device
        && d.width > 0
        && d.height > 0
        && (width > d.width || height > d.height)
    {
        return Err(format!(
            "Matriz {:.1} × {:.1} mm excede a área {:.1} × {:.1} mm de {}",
            width as f64 / 10.,
            height as f64 / 10.,
            d.width as f64 / 10.,
            d.height as f64 / 10.,
            d.name
        )
        .into());
    }
    Ok(())
}

fn preflight(
    db: &Connection,
    selection: Option<&[i64]>,
    devices: &[crate::devices::Device],
) -> Result<usize> {
    let mut stmt = db.prepare(
        "SELECT id,name,machine_id,pes FROM jobs WHERE state='pending' ORDER BY position,id",
    )?;
    let mut rows = stmt.query([])?;
    let mut found = 0usize;
    let mut errors = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        if selection.is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        found += 1;
        let name: String = row.get(1)?;
        let machine: String = row.get(2)?;
        let payload: Vec<u8> = row.get(3)?;
        let checked = crate::brother::checked_pes_dimensions(&payload)
            .and_then(|(w, h)| check_area(w, h, devices.iter().find(|d| d.id == machine)));
        if let Err(e) = checked {
            errors.push(format!("{name}: {e}"));
        }
    }
    if found == 0 || selection.is_some_and(|ids| ids.len() != found) {
        return Err("Selecione apenas matrizes pendentes.".into());
    }
    if !errors.is_empty() {
        let total = errors.len();
        errors.truncate(6);
        return Err(format!(
            "{total} matriz(es) não passaram na validação:\n{}",
            errors.join("\n")
        )
        .into());
    }
    Ok(found)
}

fn refresh_pending_addresses<'a>(
    db: &Connection,
    devices: impl IntoIterator<Item = (&'a str, Ipv4Addr)>,
) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    for (id, host) in devices {
        tx.execute(
            "UPDATE jobs SET host=?1 WHERE machine_id=?2 AND state='pending' AND host<>?1",
            params![host.to_string(), id],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn move_group(order: &mut Vec<i64>, ids: &[i64], target: i64, after: bool) -> Result<()> {
    if !order.contains(&target) {
        return Err("Drop next to a pending job".into());
    }
    if ids.contains(&target) {
        return Ok(());
    }
    let group = order
        .iter()
        .copied()
        .filter(|id| ids.contains(id))
        .collect::<Vec<_>>();
    order.retain(|id| !ids.contains(id));
    let index = order.iter().position(|id| *id == target).unwrap() + usize::from(after);
    order.splice(index..index, group);
    Ok(())
}

fn insert(db: &Connection, host: &str, machine_id: &str, name: &str, pes: &[u8]) -> Result<i64> {
    db.execute(
        "INSERT INTO jobs(host,machine_id,name,pes,state,position) VALUES (?1,?2,?3,?4,'pending',(SELECT COALESCE(MAX(position),0)+1 FROM jobs))",
        params![host, machine_id, name, pes],
    )?;
    Ok(db.last_insert_rowid())
}

fn ensure_clear(db: &Connection) -> Result<()> {
    let blocked: Option<i64> = db.query_row(
        "SELECT id FROM jobs WHERE state IN ('sending','acknowledged','uncertain') ORDER BY id LIMIT 1",
        [], |row| row.get(0)).optional()?;
    if let Some(id) = blocked {
        return Err(format!(
            "Job {id} has unresolved delivery; inspect the machine and explicitly resolve it first"
        )
        .into());
    }
    Ok(())
}

fn run_batch(
    db: &Connection,
    selection: Option<&[i64]>,
    stop: &AtomicBool,
    mut progress: impl FnMut(Progress),
    mut send: impl FnMut(&Job) -> Result<Delivery>,
) -> Result<BatchResult> {
    ensure_clear(db)?;
    let jobs = {
        let mut stmt =
            db.prepare("SELECT id,name FROM jobs WHERE state='pending' ORDER BY position,id")?;
        let mut jobs = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if let Some(ids) = selection {
            if ids.is_empty() || ids.iter().any(|id| !jobs.iter().any(|(j, _)| j == id)) {
                return Err("Select pending jobs only".into());
            }
            jobs.retain(|(id, _)| ids.contains(id));
        }
        jobs
    };
    let total = jobs.len();
    let mut completed = 0;
    progress(Progress {
        completed,
        total,
        current: None,
        last_confirmed: None,
    });
    for (id, name) in jobs {
        if stop.load(Ordering::Acquire) {
            return Ok(BatchResult {
                completed,
                total,
                stopped: true,
            });
        }
        progress(Progress {
            completed,
            total,
            current: Some((id, name)),
            last_confirmed: None,
        });
        if !run_one(db, id, &mut send)? {
            return Err(
                format!("Job {id} needs attention; inspect the queue before continuing").into(),
            );
        }
        completed += 1;
        progress(Progress {
            completed,
            total,
            current: None,
            last_confirmed: Some(id),
        });
    }
    Ok(BatchResult {
        completed,
        total,
        stopped: false,
    })
}

fn run_one(db: &Connection, id: i64, send: impl FnOnce(&Job) -> Result<Delivery>) -> Result<bool> {
    ensure_clear(db)?;
    let job = db
        .query_row(
            "SELECT host,machine_id,name,pes FROM jobs WHERE id=?1 AND state='pending'",
            [id],
            |row| {
                Ok(Job {
                    host: row.get(0)?,
                    machine_id: row.get(1)?,
                    name: row.get(2)?,
                    pes: row.get(3)?,
                })
            },
        )
        .optional()?
        .ok_or("Job not found or not pending")?;
    // Commit before any upload. A crash leaves sending, recovered as uncertain.
    db.execute(
        "UPDATE jobs SET state='sending',detail='' WHERE id=?1",
        [id],
    )?;
    let (state, detail) = match send(&job) {
        Ok(Delivery::Confirmed(name)) => ("confirmed", name),
        Ok(Delivery::Acknowledged) => ("acknowledged", "Storage verification incomplete".into()),
        Ok(Delivery::Uncertain) => ("uncertain", "Upload result uncertain".into()),
        // Brother::send returns Err only before the upload attempt.
        Err(error) => ("failed", error.to_string()),
    };
    db.execute(
        "UPDATE jobs SET state=?1,detail=?2,received_at=CASE WHEN ?1='confirmed' THEN unixepoch() ELSE NULL END WHERE id=?3",
        params![state, detail, id],
    )?;
    println!("Job {id}: {state}: {detail}");
    Ok(state == "confirmed")
}

fn resolve(db: &Connection, id: i64, resolution: &str) -> Result<()> {
    let state = match resolution {
        "received" => "operator-confirmed",
        "not-received" => "pending",
        _ => return Err("Use received or not-received after checking the machine".into()),
    };
    let changed = db.execute("UPDATE jobs SET state=?1,detail='Operator reviewed delivery',received_at=CASE WHEN ?1='operator-confirmed' THEN unixepoch() ELSE NULL END WHERE id=?2 AND state IN ('acknowledged','uncertain','failed')", params![state,id])?;
    if changed != 1 {
        return Err("Job not found or not awaiting resolution".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        initialize(&db).unwrap();
        db
    }

    fn state(db: &Connection, id: i64) -> String {
        db.query_row("SELECT state FROM jobs WHERE id=?1", [id], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn history_retains_receipts_and_protects_unresolved_jobs() {
        let db = database();
        let a = insert(&db, "host", "machine", "a.pes", b"snapshot").unwrap();
        let b = insert(&db, "host", "machine", "b.pes", b"other").unwrap();
        let c = insert(&db, "host", "machine", "c.pes", b"third").unwrap();
        run_one(&db, a, |_| Ok(Delivery::Confirmed("40001.PES".into()))).unwrap();
        run_one(&db, b, |_| Ok(Delivery::Uncertain)).unwrap();
        assert_eq!(read_history(&db).unwrap().len(), 1);
        assert!(ensure_clear(&db).is_err());
        resolve(&db, b, "received").unwrap();
        let rows = read_history(&db).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.received_at.is_some()));
        assert_eq!(rows.iter().find(|r| r.id == a).unwrap().detail, "40001.PES");
        assert_eq!(state(&db, c), "pending");
        let mut q = Queue {
            db,
            _lock: File::open("/dev/null").unwrap(),
        };
        assert!(q.remove_many(&[c, a]).is_err());
        assert_eq!(state(&q.db, c), "pending");
        assert_eq!(read_history(&q.db).unwrap().len(), 2);
    }

    #[test]
    fn legacy_receipt_keeps_unknown_timestamp() {
        let db = database();
        let a = insert(&db, "host", "machine", "a.pes", b"snapshot").unwrap();
        db.execute(
            "UPDATE jobs SET state='confirmed',detail='old.PES' WHERE id=?1",
            [a],
        )
        .unwrap();
        initialize(&db).unwrap();
        let rows = read_history(&db).unwrap();
        assert_eq!(rows[0].received_at, None);
        assert_eq!(rows[0].detail, "old.PES");
    }

    #[test]
    fn selected_batch_respects_queue_order_and_leaves_other_jobs_pending() {
        let db = database();
        let a = insert(&db, "host", "machine", "a.pes", b"a").unwrap();
        let b = insert(&db, "host", "machine", "b.pes", b"b").unwrap();
        let c = insert(&db, "host", "machine", "c.pes", b"c").unwrap();
        let mut names = vec![];
        let mut events = vec![];
        let report = run_batch(
            &db,
            Some(&[c, a]),
            &AtomicBool::new(false),
            |p| events.push(p),
            |job| {
                names.push(job.name.clone());
                Ok(Delivery::Confirmed(job.name.clone()))
            },
        )
        .unwrap();
        assert_eq!(names, ["a.pes", "c.pes"]);
        assert_eq!(state(&db, b), "pending");
        assert_eq!(
            report,
            BatchResult {
                completed: 2,
                total: 2,
                stopped: false
            }
        );
        assert_eq!(events.last().unwrap().completed, 2);
        assert!(
            run_batch(
                &db,
                Some(&[b, c]),
                &AtomicBool::new(false),
                |_| {},
                |_| panic!("invalid batch")
            )
            .is_err()
        );
        assert_eq!(state(&db, b), "pending");
    }

    #[test]
    fn stopping_batch_never_interrupts_inflight_upload() {
        let db = database();
        let a = insert(&db, "host", "machine", "a.pes", b"a").unwrap();
        let b = insert(&db, "host", "machine", "b.pes", b"b").unwrap();
        let stop = AtomicBool::new(false);
        let report = run_batch(
            &db,
            None,
            &stop,
            |_| {},
            |job| {
                assert_eq!(job.name, "a.pes");
                stop.store(true, Ordering::Release);
                Ok(Delivery::Confirmed("received".into()))
            },
        )
        .unwrap();
        assert_eq!(
            report,
            BatchResult {
                completed: 1,
                total: 2,
                stopped: true
            }
        );
        assert_eq!(state(&db, a), "confirmed");
        assert_eq!(state(&db, b), "pending");
        assert_eq!(
            run_batch(&db, None, &stop, |_| {}, |_| panic!("must not send"))
                .unwrap()
                .completed,
            0
        );
    }

    #[test]
    fn queue_order_and_atomic_removal() {
        let db = database();
        let a = insert(&db, "10.42.1.24", "machine", "a.pes", b"a").unwrap();
        let b = insert(&db, "10.42.1.24", "machine", "b.pes", b"b").unwrap();
        let c = insert(&db, "10.42.1.24", "machine", "c.pes", b"c").unwrap();
        let lock = std::fs::File::open("/dev/null").unwrap();
        let mut q = Queue { db, _lock: lock };
        q.reorder(&[b, c], -1).unwrap();
        let order = |q: &Queue| {
            let mut stmt =
                q.db.prepare("SELECT id FROM jobs ORDER BY position,id")
                    .unwrap();
            stmt.query_map([], |r| r.get::<_, i64>(0))
                .unwrap()
                .collect::<std::result::Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(order(&q), vec![b, c, a]);
        q.reorder(&[b, c], 1).unwrap();
        assert_eq!(order(&q), vec![a, b, c]);
        q.db.execute("UPDATE jobs SET state='uncertain' WHERE id=?1", [c])
            .unwrap();
        assert!(q.remove_many(&[a, c]).is_err());
        assert_eq!(order(&q), vec![a, b, c]);
        assert!(q.reorder(&[c], -1).is_err());
        q.remove_many(&[a, b]).unwrap();
        assert_eq!(order(&q), vec![c]);
    }

    #[test]
    fn preflight_rejects_invalid_payload_before_upload() {
        let db = database();
        let id = insert(&db, "10.42.1.10", "same", "broken.pes", b"invalid").unwrap();
        let error = preflight(&db, Some(&[id]), &[]).unwrap_err().to_string();
        assert!(error.contains("broken.pes"));
        assert_eq!(state(&db, id), "pending");
    }

    #[test]
    fn preflight_uses_actual_destination_area_without_implicit_rotation() {
        let d = crate::devices::Device {
            id: "a".into(),
            name: "test".into(),
            host: "10.42.1.10".parse().unwrap(),
            firmware: "".into(),
            width: 1600,
            height: 2600,
            model: 56,
            timing: None,
        };
        assert!(check_area(1600, 2600, Some(&d)).is_ok());
        assert!(check_area(2600, 1600, Some(&d)).is_err());
        assert!(check_area(1601, 1000, Some(&d)).is_err());
    }

    #[test]
    fn address_refresh_changes_only_pending_jobs_for_matching_identity() {
        let db = database();
        let a = insert(&db, "10.42.1.10", "same", "a.pes", b"a").unwrap();
        let b = insert(&db, "10.42.1.10", "same", "b.pes", b"b").unwrap();
        let c = insert(&db, "10.42.1.10", "different", "c.pes", b"c").unwrap();
        db.execute("UPDATE jobs SET state='uncertain' WHERE id=?1", [b])
            .unwrap();
        refresh_pending_addresses(&db, [("same", "10.42.1.20".parse().unwrap())]).unwrap();
        let host = |id| {
            db.query_row("SELECT host FROM jobs WHERE id=?1", [id], |r| {
                r.get::<_, String>(0)
            })
            .unwrap()
        };
        assert_eq!(host(a), "10.42.1.20");
        assert_eq!(host(b), "10.42.1.10");
        assert_eq!(host(c), "10.42.1.10");
    }

    #[test]
    fn retarget_pending_is_atomic_and_preserves_payload_and_order() {
        let db = database();
        let a = insert(&db, "10.42.1.10", "old", "same.pes", b"original").unwrap();
        let b = insert(&db, "10.42.1.10", "old", "other.pes", b"other").unwrap();
        db.execute("UPDATE jobs SET state='uncertain' WHERE id=?1", [b])
            .unwrap();
        let mut q = Queue {
            db,
            _lock: File::open("/dev/null").unwrap(),
        };
        let host = "10.42.1.20".parse().unwrap();
        let read = |q: &Queue| {
            q.db.query_row(
                "SELECT host,machine_id,pes,position FROM jobs WHERE id=?1",
                [a],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .unwrap()
        };
        let original = read(&q);
        assert!(q.retarget(&[a, b], host, "new").is_err());
        assert_eq!(read(&q), original);
        q.retarget(&[a], host, "new").unwrap();
        assert_eq!(
            read(&q),
            ("10.42.1.20".into(), "new".into(), original.2, original.3)
        );
        assert_eq!(state(&q.db, b), "uncertain");
        assert!(
            q.retarget(&[a], "203.0.113.8".parse().unwrap(), "new")
                .is_err()
        );
    }

    #[test]
    fn relative_move_preserves_group_order_and_nonpending_positions() {
        let db = database();
        let ids = (0..5)
            .map(|i| insert(&db, "host", "machine", &format!("{i}.pes"), b"snapshot").unwrap())
            .collect::<Vec<_>>();
        db.execute("UPDATE jobs SET state='confirmed' WHERE id=?1", [ids[2]])
            .unwrap();
        let mut q = Queue {
            db,
            _lock: File::open("/dev/null").unwrap(),
        };
        let read = |q: &Queue| {
            let mut stmt =
                q.db.prepare("SELECT id FROM jobs ORDER BY position,id")
                    .unwrap();
            stmt.query_map([], |r| r.get::<_, i64>(0))
                .unwrap()
                .collect::<std::result::Result<Vec<_>, _>>()
                .unwrap()
        };
        q.reorder_relative(&[ids[4], ids[1]], ids[0], false)
            .unwrap();
        assert_eq!(read(&q), vec![ids[1], ids[4], ids[2], ids[0], ids[3]]);
        q.reorder_relative(&[ids[1], ids[4]], ids[3], true).unwrap();
        let expected = vec![ids[0], ids[3], ids[2], ids[1], ids[4]];
        assert_eq!(read(&q), expected);
        assert!(q.reorder_relative(&[ids[0]], ids[2], false).is_err());
        assert!(q.reorder_relative(&[ids[2]], ids[0], false).is_err());
        assert!(q.reorder_relative(&[ids[0], 999], ids[3], true).is_err());
        q.reorder_relative(&[ids[0], ids[3]], ids[0], false)
            .unwrap();
        assert_eq!(read(&q), expected);
    }

    #[test]
    fn old_queue_migrates_without_losing_order() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE jobs(id INTEGER PRIMARY KEY,host TEXT,name TEXT,machine_id TEXT,pes BLOB,state TEXT,detail TEXT); INSERT INTO jobs VALUES(4,'a','a','a',X'00','pending','');").unwrap();
        initialize(&db).unwrap();
        assert_eq!(
            db.query_row("SELECT position FROM jobs WHERE id=4", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            4
        );
        initialize(&db).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM jobs", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn confirmed_job_cannot_run_twice() {
        let db = database();
        let id = insert(&db, "10.42.1.24", "machine", "a.pes", b"snapshot").unwrap();
        assert!(
            run_one(&db, id, |job| {
                assert_eq!(job.pes, b"snapshot");
                assert_eq!(state(&db, id), "sending");
                Ok(Delivery::Confirmed("40001.PES".into()))
            })
            .unwrap()
        );
        assert!(run_one(&db, id, |_| panic!("duplicate upload")).is_err());
    }

    #[test]
    fn uncertain_delivery_blocks_queue_until_operator_review() {
        let db = database();
        let first = insert(&db, "10.42.1.24", "machine", "a.pes", b"a").unwrap();
        let second = insert(&db, "10.42.1.24", "machine", "b.pes", b"b").unwrap();
        assert!(!run_one(&db, first, |_| Ok(Delivery::Uncertain)).unwrap());
        assert!(run_one(&db, second, |_| panic!("queue must stop")).is_err());
        resolve(&db, first, "received").unwrap();
        assert_eq!(state(&db, first), "operator-confirmed");
        assert!(run_one(&db, second, |_| Ok(Delivery::Confirmed("40002.PES".into()))).unwrap());
    }

    #[test]
    fn interrupted_send_requires_explicit_resolution() {
        let db = database();
        let id = insert(&db, "10.42.1.24", "machine", "a.pes", b"a").unwrap();
        db.execute("UPDATE jobs SET state='sending' WHERE id=?1", [id])
            .unwrap();
        initialize(&db).unwrap();
        assert_eq!(state(&db, id), "uncertain");
        assert!(ensure_clear(&db).is_err());
        resolve(&db, id, "not-received").unwrap();
        assert_eq!(state(&db, id), "pending");
    }

    #[test]
    fn failed_preflight_is_not_automatically_retried() {
        let db = database();
        let id = insert(&db, "10.42.1.24", "machine", "a.pes", b"a").unwrap();
        assert!(!run_one(&db, id, |_| Err("offline".into())).unwrap());
        assert_eq!(state(&db, id), "failed");
        assert!(run_one(&db, id, |_| panic!("must not retry")).is_err());
    }
}
