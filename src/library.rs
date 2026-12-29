use crate::pec::Design;
use rusqlite::{Connection, params};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const DECODER_VERSION: i64 = 7;

fn path_from_db_bytes(bytes: Vec<u8>) -> PathBuf {
    // SAFETY: stored bytes come only from OsStr::as_encoded_bytes on this platform.
    let path = unsafe { std::ffi::OsStr::from_encoded_bytes_unchecked(&bytes) };
    PathBuf::from(path.to_owned())
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    Ok(strip_windows_verbatim(path.canonicalize()?))
}

// Rust's Windows canonicalize adds a \\?\ prefix and expands short names.
// Normalize disk and UNC paths so stored roots match normal UI paths.
#[cfg(windows)]
fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    const VERBATIM: [u16; 4] = [92, 92, 63, 92];
    const UNC: [u16; 4] = [85, 78, 67, 92];
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.starts_with(&VERBATIM) {
        if wide.get(4..8).is_some_and(|prefix| prefix == UNC) {
            let mut unc = vec![92, 92];
            unc.extend_from_slice(&wide[8..]);
            return PathBuf::from(OsString::from_wide(&unc));
        }
        if wide.get(5) == Some(&(b':' as u16)) {
            return PathBuf::from(OsString::from_wide(&wide[4..]));
        }
    }
    path
}

#[cfg(not(windows))]
fn strip_windows_verbatim(path: PathBuf) -> PathBuf {
    path
}

fn relative_key(path: &Path, root: &Path) -> Result<String> {
    let relative = path.strip_prefix(root)?;
    let text = utf8(relative)?;
    #[cfg(windows)]
    {
        Ok(text.replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        Ok(text.to_owned())
    }
}
// Keep deletion checks from observing a move before its favorite paths are remapped.
pub(crate) static FAVORITE_PATHS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SCAN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: std::path::PathBuf,
    pub width: u16,
    pub height: u16,
    pub stitches: usize,
    pub colors: usize,
    pub has_preview: bool,
    pub error: Option<String>,
    pub revision: Option<(i64, i64, i64)>,
}

impl Entry {
    pub fn read(path: std::path::PathBuf) -> Self {
        let revision = fs::symlink_metadata(&path).ok().map(|m| signature(&m));
        if !preview_supported(&path) {
            return Self {
                path,
                revision,
                width: 0,
                height: 0,
                stitches: 0,
                colors: 0,
                has_preview: false,
                error: None,
            };
        }
        match Design::read_metadata(&path) {
            Ok(d) => Self {
                path,
                revision,
                width: d.width,
                height: d.height,
                stitches: d.stitches,
                colors: d.colors,
                has_preview: true,
                error: None,
            },
            Err(e) => Self {
                path,
                revision,
                width: 0,
                height: 0,
                stitches: 0,
                colors: 0,
                has_preview: false,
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

impl Scan {
    pub fn changed(&self) -> bool {
        self.updated != 0 || self.invalid != 0 || self.removed != 0
    }
}

#[derive(Debug, Clone)]
pub struct Collection {
    pub path: PathBuf,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Favorite {
    pub path: PathBuf,
    pub directory: bool,
}

fn favorite_missing(item: &Favorite) -> bool {
    match fs::symlink_metadata(&item.path) {
        Ok(meta) => {
            if item.directory {
                !meta.is_dir()
            } else {
                !meta.is_file()
            }
        }
        Err(e) => matches!(
            e.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
        ),
    }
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
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        // Upstream used version 2 to mark SVG compaction. Its catalogs may
        // have no favorites table, so the favorites migration owns version 3.
        if version >= 3 {
            return Ok(Self { db });
        }
        let _: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version < 1 {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS designs (
            root TEXT NOT NULL, path TEXT NOT NULL, size INTEGER NOT NULL,
            modified INTEGER NOT NULL, nanos INTEGER NOT NULL, version INTEGER NOT NULL,
            width INTEGER, height INTEGER, stitches INTEGER, colors INTEGER,
            jumps INTEGER, trims INTEGER, preview TEXT, error TEXT,
            PRIMARY KEY(root,path)
        );
        CREATE TABLE IF NOT EXISTS roots(path TEXT PRIMARY KEY);
        INSERT OR IGNORE INTO roots(path) SELECT DISTINCT root FROM designs;",
            )?;
            let named: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('roots') WHERE name='name')",
                [],
                |r| r.get(0),
            )?;
            if !named {
                tx.execute_batch("ALTER TABLE roots ADD COLUMN name TEXT NOT NULL DEFAULT '';")?;
            }
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS favorites (
                path BLOB PRIMARY KEY NOT NULL, directory INTEGER NOT NULL
            );",
        )?;
        tx.pragma_update(None, "user_version", 3)?;
        tx.commit()?;
        Ok(Self { db })
    }

    pub(crate) fn favorites(&self) -> Result<Vec<Favorite>> {
        let mut query = self
            .db
            .prepare("SELECT path, directory FROM favorites ORDER BY path")?;
        Ok(query
            .query_map([], |row| {
                Ok(Favorite {
                    path: path_from_db_bytes(row.get(0)?),
                    directory: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn set_favorite(&self, item: &Favorite, active: bool) -> Result<()> {
        let _guard = FAVORITE_PATHS_LOCK
            .lock()
            .map_err(|_| "Operação de favoritos interrompida")?;
        let key = item.path.as_os_str().as_encoded_bytes();
        if active {
            let metadata = fs::symlink_metadata(&item.path)?;
            if !item.path.is_absolute()
                || if item.directory {
                    !metadata.is_dir()
                } else {
                    !metadata.is_file() || !supported(&item.path)
                }
            {
                return Err("Item indisponível para favoritar".into());
            }
            self.db.execute(
                "INSERT OR IGNORE INTO favorites VALUES (?1, ?2)",
                params![key, item.directory],
            )?;
        } else {
            self.db
                .execute("DELETE FROM favorites WHERE path = ?1", [key])?;
        }
        Ok(())
    }

    pub(crate) fn prune_favorites(&mut self) -> Result<Vec<Favorite>> {
        let _guard = FAVORITE_PATHS_LOCK
            .lock()
            .map_err(|_| "Operação de favoritos interrompida")?;
        let mut items = self.favorites()?;
        let mut removed = Vec::new();
        items.retain(|item| {
            let absent = favorite_missing(item);
            if absent {
                removed.push(item.clone());
            }
            !absent
        });
        if !removed.is_empty() {
            let tx = self.db.transaction()?;
            for path in removed {
                if favorite_missing(&path) {
                    tx.execute(
                        "DELETE FROM favorites WHERE path = ?1 AND directory = ?2",
                        params![path.path.as_os_str().as_encoded_bytes(), path.directory],
                    )?;
                }
            }
            tx.commit()?;
            return self.favorites();
        }
        Ok(items)
    }

    pub(crate) fn relocate_favorites(&mut self, from: &Path, to: &Path) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let items = {
            let mut query = tx.prepare("SELECT path, directory FROM favorites")?;
            query
                .query_map([], |row| {
                    Ok((path_from_db_bytes(row.get(0)?), row.get::<_, bool>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (path, directory) in items {
            if let Ok(suffix) = path.strip_prefix(from) {
                let target = if suffix.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(suffix)
                };
                tx.execute(
                    "INSERT OR REPLACE INTO favorites VALUES (?1, ?2)",
                    params![target.as_os_str().as_encoded_bytes(), directory],
                )?;
                tx.execute(
                    "DELETE FROM favorites WHERE path = ?1",
                    [path.as_os_str().as_encoded_bytes()],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // Older catalogs stored generated SVGs inline. They are no longer read;
    // reclaim that space outside the UI thread, keeping all indexed metadata.
    pub fn compact_legacy_previews(&self) -> Result<()> {
        let _guard = SCAN_LOCK
            .lock()
            .map_err(|_| "Library indexing lock poisoned")?;
        let version: i64 = self
            .db
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        // Version 3 introduces favorites; version 4 records completed compaction.
        if version >= 4 {
            return Ok(());
        }
        self.db.execute(
            "UPDATE designs SET preview=NULL WHERE preview IS NOT NULL",
            [],
        )?;
        let free: i64 = self
            .db
            .pragma_query_value(None, "freelist_count", |r| r.get(0))?;
        if free > 0 {
            self.db.execute_batch("VACUUM")?;
        }
        self.db.pragma_update(None, "user_version", 4)?;
        Ok(())
    }

    pub fn scan(&mut self, root: &Path) -> Result<Scan> {
        let path = canonical(root)?;
        if !path.is_dir() {
            return Err("Library root must be a directory".into());
        }
        self.db.execute(
            "INSERT OR IGNORE INTO roots(path) VALUES (?1)",
            [utf8(&path)?],
        )?;
        self.scan_registered(&path)
    }

    // Registering a collection is independent of walking or decoding its files.
    pub fn register(&mut self, root: &Path, name: &str) -> Result<PathBuf> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Informe um nome para a biblioteca".into());
        }
        let path = canonical(root)?;
        if !path.is_dir() {
            return Err("Library root must be a directory".into());
        }
        self.db.execute("INSERT INTO roots(path,name) VALUES (?1,?2) ON CONFLICT(path) DO UPDATE SET name=excluded.name",params![utf8(&path)?,name])?;
        Ok(path)
    }

    pub fn scan_registered(&mut self, root: &Path) -> Result<Scan> {
        let _guard = SCAN_LOCK
            .lock()
            .map_err(|_| "Library indexing lock poisoned")?;
        let canonical = canonical(root)?;
        if canonical != root {
            return Err("Library root changed identity".into());
        }
        let root = canonical;
        if !root.is_dir() {
            return Err("Library root must be a directory".into());
        }
        let key = utf8(&root)?;
        // Stage expensive filesystem and decoding work in connection-local tables.
        // The persistent catalog remains readable and writable during this phase.
        self.db.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS seen(path TEXT PRIMARY KEY);
            CREATE TEMP TABLE IF NOT EXISTS staged AS SELECT * FROM designs WHERE 0;
            DELETE FROM seen; DELETE FROM staged;",
        )?;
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
                    let name = relative_key(&path, &root)?;
                    self.db
                        .prepare_cached("INSERT INTO seen VALUES (?1)")?
                        .execute([name.as_str()])?;
                    index(&self.db, key, &name, &path, &entry.metadata()?, &mut result)?;
                }
            }
        }
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let registered: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM roots WHERE path=?1)",
            [key],
            |r| r.get(0),
        )?;
        if !registered {
            return Err("Library was removed during indexing".into());
        }
        tx.execute("INSERT OR REPLACE INTO designs SELECT * FROM staged", [])?;
        result.removed = tx.execute(
            "DELETE FROM designs WHERE root=?1 AND path NOT IN (SELECT path FROM seen)",
            [key],
        )?;
        tx.commit()?;
        Ok(result)
    }

    // Compare metadata without decoding files or writing persistent tables.
    pub(crate) fn needs_scan(&self, root: &Path) -> Result<bool> {
        if canonical(root)? != root {
            return Err("Library root changed identity".into());
        }
        let mut stmt = self
            .db
            .prepare("SELECT path,size,modified,nanos,version FROM designs WHERE root=?1")?;
        let rows = stmt.query_map([utf8(root)?], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ),
            ))
        })?;
        let mut known =
            rows.collect::<std::result::Result<std::collections::HashMap<_, _>, _>>()?;
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let ty = entry.file_type()?;
                let path = entry.path();
                if ty.is_dir() {
                    pending.push(path);
                } else if ty.is_file() && supported(&path) {
                    let (size, modified, nanos) = signature(&entry.metadata()?);
                    if known.remove(&relative_key(&path, root)?)
                        != Some((size, modified, nanos, DECODER_VERSION))
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(!known.is_empty())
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

    pub fn rename(&self, root: &Path, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Informe um nome para a biblioteca".into());
        }
        if self.db.execute(
            "UPDATE roots SET name=?1 WHERE path=?2",
            params![name, utf8(root)?],
        )? != 1
        {
            return Err("Biblioteca não encontrada".into());
        }
        Ok(())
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
                let name = relative_key(folder, root)?;
                Some(if name.is_empty() {
                    String::new()
                } else {
                    format!("{name}/")
                })
            }
            _ => None,
        };
        let root = root.map(utf8).transpose()?;
        let mut stmt=self.db.prepare("SELECT root,path,width,height,stitches,colors,width IS NOT NULL AND error IS NULL,error,size,modified,nanos FROM designs WHERE (?1 IS NULL OR root=?1) AND (?2 IS NULL OR (substr(path,1,length(?2))=?2 AND instr(substr(path,length(?2)+1),'/')=0)) ORDER BY path")?;
        let rows = stmt.query_map(params![root, prefix], |r| {
            Ok(Entry {
                path: std::path::PathBuf::from(r.get::<_, String>(0)?).join(r.get::<_, String>(1)?),
                width: r.get::<_, Option<u16>>(2)?.unwrap_or_default(),
                height: r.get::<_, Option<u16>>(3)?.unwrap_or_default(),
                stitches: r.get::<_, Option<u32>>(4)?.unwrap_or_default() as usize,
                colors: r.get::<_, Option<u32>>(5)?.unwrap_or_default() as usize,
                has_preview: r.get(6)?,
                error: r.get(7)?,
                revision: Some((r.get(8)?, r.get(9)?, r.get(10)?)),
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
            } else if !preview_supported(Path::new(&path)) {
                println!("{root}/{path}\t{size} bytes\tpreview not supported");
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

pub(crate) fn supported(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "pes"
                | "pec"
                | "pxf"
                | "jef"
                | "jef+"
                | "jpx"
                | "dst"
                | "exp"
                | "vp3"
                | "vp4"
                | "vip"
                | "hus"
                | "xxx"
                | "emb"
                | "art"
                | "ofm"
                | "jan"
                | "be"
                | "pcs"
                | "pcd"
                | "pcq"
                | "pcm"
                | "sew"
                | "shv"
                | "phc"
                | "dsb"
                | "dsz"
                | "u01"
                | "u02"
                | "tbf"
                | "tap"
                | "ksm"
                | "emd"
                | "csd"
                | "10o"
                | "zsk"
                | "sst"
                | "pen"
                | "eof"
        )
    })
}
pub(crate) fn preview_supported(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["pes", "pec", "dst", "jef", "exp", "vp3"]
            .iter()
            .any(|ext| e.eq_ignore_ascii_case(ext))
    })
}

#[cfg(unix)]
fn signature(m: &Metadata) -> (i64, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (m.len() as i64, m.mtime(), m.mtime_nsec())
}

#[cfg(not(unix))]
fn signature(m: &Metadata) -> (i64, i64, i64) {
    let modified = m
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok());
    let (seconds, nanos) = modified.map_or((0, 0), |d| {
        (d.as_secs() as i64, i64::from(d.subsec_nanos()))
    });
    (m.len() as i64, seconds, nanos)
}

// Thumbnail workers only decode the visible files. A stale revision must not
// populate the cache under the catalog's older key.
pub(crate) fn thumbnail_design(path: &Path, revision: Option<(i64, i64, i64)>) -> Option<Design> {
    let before = fs::symlink_metadata(path).ok()?;
    if !before.is_file() || revision.is_some_and(|r| r != signature(&before)) {
        return None;
    }
    let design = Design::read(path).ok()?;
    let after = fs::symlink_metadata(path).ok()?;
    (after.is_file() && signature(&before) == signature(&after)).then_some(design)
}

fn index(
    db: &Connection,
    root: &str,
    name: &str,
    path: &Path,
    metadata: &Metadata,
    scan: &mut Scan,
) -> Result<()> {
    let (size, mtime, nanos) = signature(metadata);
    let unchanged:bool=db.prepare_cached("SELECT EXISTS(SELECT 1 FROM designs WHERE root=?1 AND path=?2 AND size=?3 AND modified=?4 AND nanos=?5 AND version=?6)")?.query_row(
        params![root,name,size,mtime,nanos,DECODER_VERSION],|row|row.get(0))?;
    if unchanged {
        scan.unchanged += 1;
        return Ok(());
    }
    let decoded = preview_supported(path).then(|| Design::read_metadata(path));
    if signature(&fs::symlink_metadata(path)?) != (size, mtime, nanos) {
        return Err(format!("File changed during scan: {name}; retry").into());
    }

    match decoded {
        None => {
            db.prepare_cached("INSERT INTO staged(root,path,size,modified,nanos,version) VALUES (?1,?2,?3,?4,?5,?6)")?.execute(params![root,name,size,mtime,nanos,DECODER_VERSION])?;
            scan.updated += 1;
        }
        Some(Ok(d)) => {
            db.prepare_cached("INSERT INTO staged(root,path,size,modified,nanos,version,width,height,stitches,colors,jumps,trims)
                VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)")?.execute(
                params![root,name,size,mtime,nanos,DECODER_VERSION,d.width,d.height,d.stitches as i64,d.colors as i64,d.jumps as i64,d.trims as i64])?;
            scan.updated += 1;
        }
        Some(Err(e)) => {
            db.prepare_cached(
                "INSERT INTO staged(root,path,size,modified,nanos,version,error)
                VALUES (?1,?2,?3,?4,?5,?6,?7)",
            )?
            .execute(params![
                root,
                name,
                size,
                mtime,
                nanos,
                DECODER_VERSION,
                e.to_string()
            ])?;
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
    fn opens_upstream_catalog_with_metadata_only_and_no_favorites_table() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical(dir.path()).unwrap();
        let path = root.join("sample.exp");
        fs::write(&path, [10, 20]).unwrap();
        let db_path = root.join("library.sqlite3");
        let mut lib = Library::new(Connection::open(&db_path).unwrap()).unwrap();
        lib.scan(&root).unwrap();
        lib.db
            .execute_batch(
                "UPDATE designs SET preview=NULL; DROP TABLE favorites; PRAGMA user_version=2;",
            )
            .unwrap();
        drop(lib);

        let lib = Library::new(Connection::open(&db_path).unwrap()).unwrap();
        let entries = lib.entries_at(Some(&root), Some(&root)).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].has_preview);
        assert!(lib.favorites().unwrap().is_empty());
        let item = Favorite {
            path,
            directory: false,
        };
        lib.set_favorite(&item, true).unwrap();
        assert_eq!(lib.favorites().unwrap(), [item]);
    }

    #[test]
    fn favorites_persist_follow_relocations_and_prune_missing_items() {
        let root = std::env::temp_dir().join(format!("stitchhub-favorites-{}", std::process::id()));
        let from = root.join("from");
        let to = root.join("to");
        fs::create_dir_all(&from).unwrap();
        let db = root.join("library.sqlite3");
        {
            let mut legacy = Library::new(Connection::open(&db).unwrap()).unwrap();
            legacy.register(&root, "Coleção existente").unwrap();
            legacy
                .db
                .execute_batch("DROP TABLE favorites; PRAGMA user_version = 1;")
                .unwrap();
        }
        let folder = Favorite {
            path: from.clone(),
            directory: true,
        };
        let file = Favorite {
            path: from.join("design.dst"),
            directory: false,
        };
        fs::write(&file.path, []).unwrap();
        {
            let lib = Library::new(Connection::open(&db).unwrap()).unwrap();
            assert_eq!(lib.collections().unwrap()[0].name, "Coleção existente");
            lib.set_favorite(&folder, true).unwrap();
            lib.set_favorite(&file, true).unwrap();
            lib.set_favorite(&file, true).unwrap();
            assert_eq!(lib.favorites().unwrap(), [folder, file]);
        }

        let mut lib = Library::new(Connection::open(&db).unwrap()).unwrap();
        fs::rename(&from, &to).unwrap();
        lib.relocate_favorites(&from, &to).unwrap();
        let mut items = lib.favorites().unwrap();
        assert_eq!(items[0].path, to);
        assert_eq!(items[1].path, to.join("design.dst"));
        fs::remove_file(&items[1].path).unwrap();
        items.pop();
        assert_eq!(lib.prune_favorites().unwrap(), items);
        lib.set_favorite(&items[0], false).unwrap();
        assert!(lib.favorites().unwrap().is_empty());
        drop(lib);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_catalog_changes_trigger_refresh() {
        assert!(
            !Scan {
                unchanged: 15031,
                ..Scan::default()
            }
            .changed()
        );
        assert!(
            Scan {
                updated: 1,
                ..Scan::default()
            }
            .changed()
        );
        assert!(
            Scan {
                invalid: 1,
                ..Scan::default()
            }
            .changed()
        );
        assert!(
            Scan {
                removed: 1,
                ..Scan::default()
            }
            .changed()
        );
    }

    #[test]
    fn compaction_preserves_metadata_and_unavailable_collections() {
        let lib = Library::new(Connection::open_in_memory().unwrap()).unwrap();
        lib.db
            .execute(
                "INSERT INTO roots(path,name) VALUES ('/offline','Archive')",
                [],
            )
            .unwrap();
        lib.db.execute(
            "INSERT INTO designs(root,path,size,modified,nanos,version,width,height,stitches,colors,preview)
             VALUES ('/offline','sample.pes',5,1,0,7,100,200,12,3,zeroblob(100000))", [],
        ).unwrap();
        let entries = lib.entries(None).unwrap();
        let pages: i64 = lib
            .db
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .unwrap();
        lib.compact_legacy_previews().unwrap();
        lib.compact_legacy_previews().unwrap();
        assert_eq!(lib.entries(None).unwrap(), entries);
        assert_eq!(lib.collections().unwrap()[0].name, "Archive");
        assert!(
            lib.db
                .query_row("SELECT preview IS NULL FROM designs", [], |r| r
                    .get::<_, bool>(0))
                .unwrap()
        );
        let compacted: i64 = lib
            .db
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .unwrap();
        assert!(compacted < pages);
    }

    #[test]
    fn rename_preserves_catalog_and_does_not_require_folder_access() {
        let lib = Library::new(Connection::open_in_memory().unwrap()).unwrap();
        let path = Path::new("/unavailable/collection");
        lib.db
            .execute(
                "INSERT INTO roots(path,name) VALUES (?1,'Old')",
                [utf8(path).unwrap()],
            )
            .unwrap();
        lib.db.execute("INSERT INTO designs(root,path,size,modified,nanos,version) VALUES (?1,'sample.pes',5,0,0,1)",[utf8(path).unwrap()]).unwrap();
        assert!(lib.rename(path, "  ").is_err());
        assert!(lib.rename(Path::new("/missing"), "New").is_err());
        lib.rename(path, " New ").unwrap();
        assert_eq!(lib.collections().unwrap()[0].name, "New");
        assert_eq!(lib.entries(None).unwrap().len(), 1);
        assert_eq!(lib.roots().unwrap(), vec![path.to_path_buf()]);
    }

    #[test]
    fn recognized_formats_are_not_confused_with_decoding_support() {
        for path in ["a.PES", "b.PXF", "c.jef", "d.DST", "e.Emb", "f.vp3"] {
            assert!(supported(Path::new(path)));
        }
        for path in ["a.pdf", "a.jpg", "a.zip", "a.txt", "a"] {
            assert!(!supported(Path::new(path)));
        }
        let entry = Entry::read(PathBuf::from("design.pxf"));
        assert!(!entry.has_preview && entry.error.is_none());
    }

    #[test]
    fn registration_is_visible_before_scan_and_removal_is_not_undone() {
        let root = std::env::temp_dir().join(format!("stitchhub-register-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        fs::write(root.join("a.PXF"), b"placeholder").unwrap();
        fs::write(root.join("other.pdf"), b"not embroidery").unwrap();
        let mut lib = Library::new(Connection::open_in_memory().unwrap()).unwrap();
        let root = lib.register(&root, "Named").unwrap();
        assert_eq!(lib.collections().unwrap()[0].name, "Named");
        assert!(lib.entries(None).unwrap().is_empty());
        let (_, files) = browse(&root).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(lib.scan_registered(&root).unwrap().updated, 1);
        let entries = lib.entries(None).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].error.is_none());
        lib.forget(&root).unwrap();
        assert!(lib.scan_registered(&root).is_err());
        assert!(lib.collections().unwrap().is_empty());
    }

    #[test]
    fn detects_catalog_changes_without_writing_and_preserves_unavailable_root() {
        let root = std::env::temp_dir().join(format!("stitchhub-watch-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let folder = root.join("library");
        fs::create_dir(&folder).unwrap();
        let mut lib = Library::new(Connection::open_in_memory().unwrap()).unwrap();
        let path = lib.register(&folder, "Test").unwrap();
        assert!(!lib.needs_scan(&path).unwrap());
        fs::create_dir(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/a.exp"), [10, 20, 5, 6]).unwrap();
        assert!(lib.needs_scan(&path).unwrap());
        assert!(lib.entries(None).unwrap().is_empty());
        lib.scan_registered(&path).unwrap();
        assert!(!lib.needs_scan(&path).unwrap());
        let entry = lib.entries(None).unwrap().pop().unwrap();
        assert!(entry.has_preview);
        assert!(
            lib.db
                .query_row("SELECT preview IS NULL FROM designs", [], |r| r
                    .get::<_, bool>(0))
                .unwrap()
        );
        assert!(
            thumbnail_design(&entry.path, entry.revision)
                .unwrap()
                .svg()
                .contains("<svg")
        );
        fs::write(folder.join("ignore.txt"), b"ignore").unwrap();
        assert!(!lib.needs_scan(&path).unwrap());
        fs::write(folder.join("sub/a.exp"), [10, 20, 5, 6, 3, 2]).unwrap();
        assert!(thumbnail_design(&entry.path, entry.revision).is_none());
        assert!(lib.needs_scan(&path).unwrap());
        lib.scan_registered(&path).unwrap();
        assert_eq!(lib.entries(None).unwrap()[0].stitches, 3);
        fs::rename(&folder, root.join("offline")).unwrap();
        assert!(lib.needs_scan(&path).is_err());
        assert!(lib.scan_registered(&path).is_err());
        assert_eq!(lib.entries(None).unwrap().len(), 1);
        fs::rename(root.join("offline"), &folder).unwrap();
        fs::remove_file(folder.join("sub/a.exp")).unwrap();
        assert!(lib.needs_scan(&path).unwrap());
        lib.scan_registered(&path).unwrap();
        assert!(lib.entries(None).unwrap().is_empty());
        assert!(!lib.needs_scan(&path).unwrap());
    }

    #[test]
    fn incremental_scan_and_removed_files() {
        let temp_path =
            std::env::temp_dir().join(format!("stitchhub-library-test-{}", std::process::id()));
        fs::create_dir(&temp_path).unwrap();
        let temp = canonical(&temp_path).unwrap();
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
        #[cfg(unix)]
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
        lib.scan_registered(&temp.join("sub")).unwrap();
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
        assert_eq!(lib.roots().unwrap(), vec![canonical(&temp).unwrap()]);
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
