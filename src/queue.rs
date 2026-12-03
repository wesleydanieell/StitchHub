use crate::brother::{Brother, Delivery, read_pes};
use rusqlite::{Connection, OptionalExtension, params};
use std::fs::{File, OpenOptions};
use std::net::Ipv4Addr;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub struct JobView {
    pub id: i64,
    pub name: String,
    pub host: String,
    pub state: String,
    pub preview: Option<String>,
}

pub fn views() -> Result<Vec<JobView>> {
    let path = crate::data_dir()?.join("queue.sqlite3");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    let mut stmt = db.prepare("SELECT id,name,host,state,pes FROM jobs ORDER BY id")?;
    let rows = stmt.query_map([], |r| {
        let pes: Vec<u8> = r.get(4)?;
        Ok(JobView {
            id: r.get(0)?,
            name: r.get(1)?,
            host: r.get(2)?,
            state: r.get(3)?,
            preview: crate::pec::preview_bytes(&pes),
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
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
        let machine = Brother::new(host)?;
        let machine_id = machine
            .info()?
            .machine_id
            .filter(|id| !id.is_empty())
            .ok_or("Machine did not report a stable ID")?;
        insert(&self.db, &host.to_string(), &machine_id, &name, &pes)
    }

    pub fn add_batch(&mut self, host: Ipv4Addr, paths: &[std::path::PathBuf]) -> Result<()> {
        let designs = paths
            .iter()
            .map(|p| read_pes(p))
            .collect::<Result<Vec<_>>>()?;
        let machine_id = Brother::new(host)?
            .info()?
            .machine_id
            .filter(|id| !id.is_empty())
            .ok_or("Machine did not report a stable ID")?;
        let tx = self.db.transaction()?;
        for (name, pes) in designs {
            insert(&tx, &host.to_string(), &machine_id, &name, &pes)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove(&self, id: i64) -> Result<()> {
        if self.db.execute("DELETE FROM jobs WHERE id=?1 AND state IN ('pending','failed','confirmed','operator-confirmed')",[id])?!=1 {
            return Err("Resolve uncertain deliveries before removing them".into());
        }
        Ok(())
    }

    pub fn list(&self) -> Result<()> {
        let mut stmt = self
            .db
            .prepare("SELECT id, host, name, length(pes), state, detail FROM jobs ORDER BY id")?;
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

    pub fn run(&self, only: Option<i64>) -> Result<()> {
        self.ensure_clear()?;
        loop {
            let next = match only {
                Some(id) => Some(id),
                None => self
                    .db
                    .query_row(
                        "SELECT id FROM jobs WHERE state='pending' ORDER BY id LIMIT 1",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?,
            };
            let Some(id) = next else { return Ok(()) };
            let confirmed = run_one(&self.db, id, |job| {
                Brother::new(job.host.parse()?)?.send(&job.machine_id, &job.name, &job.pes)
            })?;
            if !confirmed {
                return Err(format!(
                    "Job {id} needs attention; inspect queue list before continuing"
                )
                .into());
            }
            if only.is_some() {
                return Ok(());
            }
        }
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
    Ok(())
}

fn insert(db: &Connection, host: &str, machine_id: &str, name: &str, pes: &[u8]) -> Result<i64> {
    db.execute(
        "INSERT INTO jobs(host,machine_id,name,pes,state) VALUES (?1,?2,?3,?4,'pending')",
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
        "UPDATE jobs SET state=?1,detail=?2 WHERE id=?3",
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
    let changed = db.execute("UPDATE jobs SET state=?1,detail='Operator reviewed delivery' WHERE id=?2 AND state IN ('acknowledged','uncertain','failed')", params![state,id])?;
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
