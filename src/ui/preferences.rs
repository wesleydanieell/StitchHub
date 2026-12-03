use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub show_files: bool,
    pub show_hidden: bool,
    pub auto_monitor: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_files: false,
            show_hidden: false,
            auto_monitor: true,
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
        let p = path()?;
        let temp = p.with_extension("tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temp, p)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
