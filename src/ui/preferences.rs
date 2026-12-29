use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub show_files: bool,
    pub show_hidden: bool,
    pub auto_monitor: bool,
    pub open_app: Option<String>,
    pub planning: crate::planning::Settings,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_files: false,
            show_hidden: false,
            auto_monitor: true,
            open_app: None,
            planning: Default::default(),
        }
    }
}

fn path() -> Result<PathBuf, Box<dyn std::error::Error>> {
    Ok(crate::data_dir()?.join("preferences.json"))
}
impl Preferences {
    pub fn load() -> Result<Self, Box<dyn std::error::Error>> {
        match fs::read(path()?) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.save_at(&path()?)
    }

    fn save_at(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let bytes = serde_json::to_vec_pretty(self)?;
        // Exclusively create a private temporary file beside the destination.
        // Never follow a pre-existing temporary symlink or truncate its target.
        for _ in 0..16 {
            let temp = path.with_extension(format!(
                "tmp-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = match options.open(&temp) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            };
            let written = file.write_all(&bytes).and_then(|()| file.sync_all());
            drop(file);
            let result = written.and_then(|()| fs::rename(&temp, path));
            if result.is_err() {
                let _ = fs::remove_file(&temp);
            }
            return Ok(result?);
        }
        Err("Unable to allocate a preferences temporary file".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(unix)]
    fn preference_save_does_not_follow_legacy_temporary_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir =
            std::env::temp_dir().join(format!("stitchhub-preferences-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("preferences.json");
        let victim = dir.join("untouched");
        fs::write(&victim, b"original").unwrap();
        symlink(&victim, path.with_extension("tmp")).unwrap();
        let pref = Preferences {
            show_hidden: true,
            open_app: Some("zigzag-studio.desktop".into()),
            ..Default::default()
        };
        pref.save_at(&path).unwrap();
        let saved: Preferences = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(saved.show_hidden);
        assert_eq!(saved.open_app.as_deref(), Some("zigzag-studio.desktop"));
        assert_eq!(fs::read(&victim).unwrap(), b"original");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn folders_only_by_default() {
        assert!(!Preferences::default().show_files);
        assert!(
            serde_json::from_str::<Preferences>("{}")
                .unwrap()
                .auto_monitor
        );
        assert!(
            !serde_json::from_str::<Preferences>("{}")
                .unwrap()
                .show_files
        );
        assert!(
            serde_json::from_str::<Preferences>(r#"{"show_files":true}"#)
                .unwrap()
                .show_files
        );
    }
}
