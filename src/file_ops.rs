// Local matrix file operations. GIO provides exclusive destination creation
// and native moves, including copy/delete fallback across filesystems.
use gtk::{gio, prelude::*};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Copy,
    Move,
}
pub(crate) struct FileResult {
    pub source: PathBuf,
    pub outcome: std::result::Result<PathBuf, String>,
}

fn apply(op: Operation, source: &Path, target: &Path) -> Result<()> {
    if !source.is_absolute() || !target.is_absolute() {
        return Err("Use caminhos locais absolutos.".into());
    }
    if !crate::library::supported(source) || !fs::symlink_metadata(source)?.is_file() {
        return Err("A origem deve ser um arquivo regular de bordado.".into());
    }
    if source == target {
        return Err("A origem e o destino são iguais.".into());
    }
    if fs::symlink_metadata(target).is_ok() {
        return Err("Já existe um item com esse nome.".into());
    }
    let from = gio::File::for_path(source);
    let to = gio::File::for_path(target);
    let flags = gio::FileCopyFlags::NOFOLLOW_SYMLINKS;
    match op {
        Operation::Copy => from.copy(&to, flags, gio::Cancellable::NONE, None)?,
        Operation::Move => from.move_(&to, flags, gio::Cancellable::NONE, None)?,
    }
    Ok(())
}

pub(crate) fn rename_target(source: &Path, stem: &str) -> Result<PathBuf> {
    if stem.trim().is_empty() || stem == "." || stem == ".." || stem.contains(['/', '\0']) {
        return Err("Informe um nome de arquivo válido, sem barras.".into());
    }
    let ext = source.extension().ok_or("Arquivo sem extensão")?;
    let mut name = std::ffi::OsString::from(stem);
    name.push(".");
    name.push(ext);
    Ok(source.with_file_name(name))
}

pub(crate) fn rename(source: &Path, stem: &str) -> Result<PathBuf> {
    let target = rename_target(source, stem)?;
    apply(Operation::Move, source, &target)?;
    Ok(target)
}

pub(crate) fn batch(op: Operation, sources: &[PathBuf], folder: &Path) -> Result<Vec<FileResult>> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("Escolha uma pasta local existente.".into());
    }
    let folder = folder.canonicalize()?;
    let mut counts = HashMap::new();
    let targets = sources
        .iter()
        .map(|p| {
            p.file_name().map(|name| {
                let target = folder.join(name);
                *counts.entry(target.clone()).or_insert(0usize) += 1;
                target
            })
        })
        .collect::<Vec<_>>();
    Ok(sources
        .iter()
        .zip(targets)
        .map(|(source, target)| {
            let outcome = match target {
                None => Err("Nome de arquivo inválido.".into()),
                Some(p) if counts[&p] > 1 => Err("Nomes duplicados no lote.".into()),
                Some(p) => apply(op, source, &p).map(|()| p).map_err(|e| e.to_string()),
            };
            FileResult {
                source: source.clone(),
                outcome,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn operations_preserve_bytes_and_reject_conflicts() {
        let root = std::env::temp_dir().join(format!("stitchhub-file-ops-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let folder = root.join("out");
        fs::create_dir(&folder).unwrap();
        let a = root.join("a.PES");
        fs::write(&a, b"original").unwrap();
        let b = root.join("b.dst");
        fs::write(&b, b"second").unwrap();
        let link = root.join("link.pes");
        std::os::unix::fs::symlink(&a, &link).unwrap();
        fs::write(folder.join("b.dst"), b"existing").unwrap();
        let rows = batch(
            Operation::Copy,
            &[a.clone(), b.clone(), link.clone()],
            &folder,
        )
        .unwrap();
        assert!(rows[0].outcome.is_ok());
        assert!(rows[1].outcome.is_err() && rows[2].outcome.is_err());
        assert_eq!(fs::read(&a).unwrap(), b"original");
        assert_eq!(fs::read(folder.join("a.PES")).unwrap(), b"original");
        assert_eq!(fs::read(folder.join("b.dst")).unwrap(), b"existing");
        assert!(rename(&a, "../escape").is_err());
        assert!(rename(&a, "a").is_err());
        let renamed = rename(&a, "new.name").unwrap();
        assert_eq!(renamed.file_name().unwrap(), "new.name.PES");
        assert!(!a.exists());
        let rows = batch(Operation::Move, &[renamed.clone(), b.clone()], &folder).unwrap();
        assert!(rows[0].outcome.is_ok() && rows[1].outcome.is_err());
        assert!(!renamed.exists());
        assert!(b.exists());
        assert_eq!(fs::read(folder.join("new.name.PES")).unwrap(), b"original");
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        let duplicate = other.join("b.dst");
        fs::write(&duplicate, b"other").unwrap();
        let rows = batch(Operation::Move, &[b.clone(), duplicate.clone()], &folder).unwrap();
        assert!(rows.iter().all(|r| r.outcome.is_err()));
        assert!(b.exists() && duplicate.exists());
    }
}
