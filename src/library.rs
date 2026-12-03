use crate::pec::Design;
use rusqlite::{Connection, Transaction, params};
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const DECODER_VERSION: i64 = 1;

#[derive(Debug)]
pub struct Entry {
    pub path: std::path::PathBuf,
    pub width: u16,
    pub height: u16,
    pub stitches: usize,
    pub colors: usize,
    pub preview: Option<String>,
    pub error: Option<String>,
}

impl Entry {
    pub fn read(path: std::path::PathBuf) -> Self {
        match Design::read(&path) {
            Ok(d) => Self {
                path,
                width: d.width,
                height: d.height,
                stitches: d.stitches,
                colors: d.colors,
                preview: Some(d.svg()),
                error: None,
            },
            Err(e) => Self {
                path,
                width: 0,
                height: 0,
                stitches: 0,
                colors: 0,
                preview: None,
                error: Some(e.to_string()),
            },
        }
    }
}

pub fn browse(root: &Path) -> Result<(Vec<std::path::PathBuf>, Vec<Entry>)> {
    let mut folders = Vec::new();
    let mut entries = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            folders.push(entry.path());
        } else if ty.is_file() && supported(&entry.path()) {
            entries.push(Entry::read(entry.path()));
        }
    }
    folders.sort();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((folders, entries))
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Scan {
    pub updated: usize,
    pub unchanged: usize,
    pub invalid: usize,
    pub removed: usize,
}

#[derive(Debug, Clone)]
pub struct Collection {
    pub path: PathBuf,
    pub name: String,
}

pub struct Library {
    db: Connection,
}

impl Library {
    pub fn open() -> Result<Self> {
        let directory = crate::data_dir()?;
        Self::new(Connection::open(directory.join("library.sqlite3"))?)
    }

    fn new(mut db: Connection) -> Result<Self> {
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS designs (
            root TEXT NOT NULL, path TEXT NOT NULL, size INTEGER NOT NULL,
            modified INTEGER NOT NULL, nanos INTEGER NOT NULL, version INTEGER NOT NULL,
            width INTEGER, height INTEGER, stitches INTEGER, colors INTEGER,
            jumps INTEGER, trims INTEGER, preview TEXT, error TEXT,
            PRIMARY KEY(root,path)
        );
        CREATE TABLE IF NOT EXISTS roots(path TEXT PRIMARY KEY);
        INSERT OR IGNORE INTO roots(path) SELECT DISTINCT root FROM designs;
        CREATE TEMP TABLE IF NOT EXISTS seen(path TEXT PRIMARY KEY);",
        )?;
        let named: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('roots') WHERE name='name')",
            [],
            |r| r.get(0),
        )?;
        if !named {
            tx.execute_batch("ALTER TABLE roots ADD COLUMN name TEXT NOT NULL DEFAULT '';")?;
        }
        tx.commit()?;
        Ok(Self { db })
    }

    pub fn scan(&mut self, root: &Path) -> Result<Scan> {
        self.scan_named(root, None)
    }

    pub fn register(&mut self, root: &Path, name: &str) -> Result<Scan> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Informe um nome para a biblioteca".into());
        }
        self.scan_named(root, Some(name))
    }

    fn scan_named(&mut self, root: &Path, name: Option<&str>) -> Result<Scan> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err("Library root must be a directory".into());
        }
        let key = utf8(&root)?;
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM seen", [])?;
        let mut result = Scan::default();
        let mut pending = vec![root.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let ty = entry.file_type()?;
                if ty.is_dir() {
                    pending.push(entry.path());
                } else if ty.is_file() && supported(&entry.path()) {
                    let path = entry.path();
                    let relative = path.strip_prefix(&root)?;
                    let name = utf8(relative)?;
                    tx.execute("INSERT INTO seen VALUES (?1)", [name])?;
                    index(&tx, key, name, &path, &entry.metadata()?, &mut result)?;
                }
            }
        }
        result.removed = tx.execute(
            "DELETE FROM designs WHERE root=?1 AND path NOT IN (SELECT path FROM seen)",
            [key],
        )?;
        tx.execute("INSERT OR IGNORE INTO roots(path) VALUES (?1)", [key])?;
        if let Some(name) = name {
            tx.execute("UPDATE roots SET name=?1 WHERE path=?2", params![name, key])?;
        }
        tx.commit()?;
        Ok(result)
    }

    pub fn roots(&self) -> Result<Vec<std::path::PathBuf>> {
        let mut stmt = self.db.prepare("SELECT path FROM roots ORDER BY path")?;
        Ok(stmt
            .query_map([], |r| Ok(std::path::PathBuf::from(r.get::<_, String>(0)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn collections(&self) -> Result<Vec<Collection>> {
        let mut stmt = self
            .db
            .prepare("SELECT path,name FROM roots ORDER BY name COLLATE NOCASE,path")?;
        let rows = stmt.query_map([], |r| {
            let path = PathBuf::from(r.get::<_, String>(0)?);
            let name: String = r.get(1)?;
            let name = if name.is_empty() {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            } else {
                name
            };
            Ok(Collection { path, name })
        })?;
        let mut collections = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        collections.sort_by_key(|c| c.name.to_lowercase());
        Ok(collections)
    }

    pub fn forget(&mut self, root: &Path) -> Result<()> {
        let key = utf8(root)?;
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM designs WHERE root=?1", [key])?;
        tx.execute("DELETE FROM roots WHERE path=?1", [key])?;
        tx.commit()?;
        Ok(())
    }

    pub fn entries(&self, root: Option<&Path>) -> Result<Vec<Entry>> {
        self.entries_at(root, None)
    }

    pub fn entries_at(&self, root: Option<&Path>, folder: Option<&Path>) -> Result<Vec<Entry>> {
        let prefix = match (root, folder) {
            (Some(root), Some(folder)) => {
                let relative = folder.strip_prefix(root)?;
                let name = utf8(relative)?;
                Some(if name.is_empty() {
                    String::new()
                } else {
                    format!("{name}/")
                })
            }
            _ => None,
        };
        let root = root.map(utf8).transpose()?;
        let mut stmt=self.db.prepare("SELECT root,path,width,height,stitches,colors,preview,error FROM designs WHERE (?1 IS NULL OR root=?1) AND (?2 IS NULL OR (substr(path,1,length(?2))=?2 AND instr(substr(path,length(?2)+1),'/')=0)) ORDER BY path")?;
        let rows = stmt.query_map(params![root, prefix], |r| {
            Ok(Entry {
                path: std::path::PathBuf::from(r.get::<_, String>(0)?).join(r.get::<_, String>(1)?),
                width: r.get::<_, Option<u16>>(2)?.unwrap_or_default(),
                height: r.get::<_, Option<u16>>(3)?.unwrap_or_default(),
                stitches: r.get::<_, Option<u32>>(4)?.unwrap_or_default() as usize,
                colors: r.get::<_, Option<u32>>(5)?.unwrap_or_default() as usize,
                preview: r.get(6)?,
                error: r.get(7)?,
            })
        })?;
        let mut entries = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        if root.is_none() {
            let mut seen = std::collections::HashSet::new();
            entries.retain(|e| seen.insert(e.path.clone()));
        }
        Ok(entries)
    }

    pub fn list(&self, query: &str) -> Result<()> {
        let mut stmt=self.db.prepare("SELECT root,path,size,width,height,stitches,colors,error
            FROM designs WHERE instr(lower(path),lower(?1))>0 OR instr(lower(root),lower(?1))>0 OR ?1=''
            ORDER BY root,path")?;
        let mut rows = stmt.query([query])?;
        while let Some(row) = rows.next()? {
            let root: String = row.get(0)?;
            let path: String = row.get(1)?;
            let size: i64 = row.get(2)?;
            let error: Option<String> = row.get(7)?;
            if let Some(error) = error {
                println!("{root}/{path}\t{size} bytes\tinvalid: {error}");
            } else {
                let width: i64 = row.get(3)?;
                let height: i64 = row.get(4)?;
                let stitches: i64 = row.get(5)?;
                let colors: i64 = row.get(6)?;
                println!(
                    "{root}/{path}\t{:.1} × {:.1} mm\t{stitches} stitches\t{colors} blocks\t{size} bytes",
                    width as f64 / 10.0,
                    height as f64 / 10.0
                );
            }
        }
        Ok(())
    }
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| "Non-UTF-8 library path is not supported".into())
}

fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pes") || e.eq_ignore_ascii_case("pec"))
}

fn signature(m: &Metadata) -> (i64, i64, i64) {
    (m.len() as i64, m.mtime(), m.mtime_nsec())
}

fn index(
    tx: &Transaction<'_>,
    root: &str,
    name: &str,
    path: &Path,
    metadata: &Metadata,
    scan: &mut Scan,
) -> Result<()> {
    let (size, mtime, nanos) = signature(metadata);
    let unchanged:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM designs WHERE root=?1 AND path=?2 AND size=?3 AND modified=?4 AND nanos=?5 AND version=?6)",
        params![root,name,size,mtime,nanos,DECODER_VERSION],|row|row.get(0))?;
    if unchanged {
        scan.unchanged += 1;
        return Ok(());
    }
    let decoded = Design::read(path);
    if signature(&fs::symlink_metadata(path)?) != (size, mtime, nanos) {
        return Err(format!("File changed during scan: {name}; retry").into());
    }
    tx.execute(
        "DELETE FROM designs WHERE root=?1 AND path=?2",
        params![root, name],
    )?;
    match decoded {
        Ok(d) => {
            tx.execute("INSERT INTO designs(root,path,size,modified,nanos,version,width,height,stitches,colors,jumps,trims,preview)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![root,name,size,mtime,nanos,DECODER_VERSION,d.width,d.height,d.stitches as i64,d.colors as i64,d.jumps as i64,d.trims as i64,d.svg()])?;
            scan.updated += 1;
        }
        Err(e) => {
            tx.execute(
                "INSERT INTO designs(root,path,size,modified,nanos,version,error)
                VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    root,
                    name,
                    size,
                    mtime,
                    nanos,
                    DECODER_VERSION,
                    e.to_string()
                ],
            )?;
            scan.invalid += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn incremental_scan_and_removed_files() {
        let temp =
            std::env::temp_dir().join(format!("stitchhub-library-test-{}", std::process::id()));
        fs::create_dir(&temp).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(temp.clone());
        fs::create_dir(temp.join("sub")).unwrap();
        fs::write(temp.join("sub/a.PES"), b"broken").unwrap();
        fs::write(temp.join("ignored.txt"), b"ignored").unwrap();
        std::os::unix::fs::symlink(&temp, temp.join("loop")).unwrap();
        let mut lib = Library::new(Connection::open_in_memory().unwrap()).unwrap();
        assert_eq!(
            lib.scan(&temp).unwrap(),
            Scan {
                invalid: 1,
                ..Scan::default()
            }
        );
        assert_eq!(
            lib.scan(&temp).unwrap(),
            Scan {
                unchanged: 1,
                ..Scan::default()
            }
        );
        fs::write(temp.join("sub/a.PES"), b"broken changed").unwrap();
        assert_eq!(
            lib.scan(&temp).unwrap(),
            Scan {
                invalid: 1,
                ..Scan::default()
            }
        );
        lib.register(&temp, "Coleção principal").unwrap();
        assert_eq!(lib.collections().unwrap()[0].name, "Coleção principal");
        lib.scan(&temp).unwrap();
        assert_eq!(lib.collections().unwrap()[0].name, "Coleção principal");
        lib.register(&temp.join("sub"), "Segunda coleção").unwrap();
        assert_eq!(lib.collections().unwrap().len(), 2);
        assert_eq!(lib.entries(None).unwrap().len(), 1);
        assert!(lib.entries_at(Some(&temp), Some(&temp)).unwrap().is_empty());
        assert_eq!(
            lib.entries_at(Some(&temp), Some(&temp.join("sub")))
                .unwrap()
                .len(),
            1
        );
        lib.forget(&temp.join("sub")).unwrap();
        assert!(temp.join("sub/a.PES").exists());
        assert_eq!(lib.roots().unwrap(), vec![temp.canonicalize().unwrap()]);
        assert_eq!(lib.entries(None).unwrap().len(), 1);
        assert!(lib.entries(None).unwrap()[0].error.is_some());
        let (folders, files) = browse(&temp).unwrap();
        assert_eq!(folders, vec![temp.join("sub")]);
        assert!(files.is_empty());
        fs::remove_file(temp.join("sub/a.PES")).unwrap();
        assert_eq!(
            lib.scan(&temp).unwrap(),
            Scan {
                removed: 1,
                ..Scan::default()
            }
        );
        assert_eq!(lib.roots().unwrap().len(), 1);
        assert!(lib.entries(None).unwrap().is_empty());
    }
}
