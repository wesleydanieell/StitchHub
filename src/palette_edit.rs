use crate::{
    pec::{self, Design},
    pes_colors::{self, Thread},
    pes_writer,
    stitch_steps::{ColorOverrides, effective_color},
};
use gtk::{gio, prelude::*};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) struct PaletteEdit {
    pub design: Design,
    pub thread_labels: Vec<String>,
    original: Original,
}

struct Original {
    target: Option<(PathBuf, String)>,
    bytes: Vec<u8>,
    rgb_offsets: Vec<usize>,
    addendum: Option<usize>,
}

fn info(file: &gio::File) -> Result<gio::FileInfo> {
    Ok(file.query_info(
        "standard::type,etag::value",
        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        gio::Cancellable::NONE,
    )?)
}

impl PaletteEdit {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let file = gio::File::for_path(path);
        let before = info(&file)?;
        if !std::fs::metadata(path)?.is_file() {
            return Err("Selecione um arquivo de matriz regular.".into());
        }
        let bytes = Design::source_bytes(path)?;
        let after = info(&file)?;
        if before.file_type() != after.file_type() || before.etag() != after.etag() {
            return Err("O arquivo mudou durante a leitura. Abra a matriz novamente.".into());
        }
        let design = Design::decode_source(path, &bytes, pec::DecodeMode::Simulation)?;
        let target = if after.file_type() == gio::FileType::Regular
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pes"))
        {
            after
                .etag()
                .map(|tag| (path.to_path_buf(), tag.to_string()))
        } else {
            None
        };
        Ok(Self::from_bytes(design, bytes, target))
    }

    pub(crate) fn queued(bytes: Vec<u8>) -> Result<Self> {
        Ok(Self::from_bytes(
            pec::decode_simulation(&bytes)?,
            bytes,
            None,
        ))
    }

    fn from_bytes(design: Design, bytes: Vec<u8>, target: Option<(PathBuf, String)>) -> Self {
        let threads = pes_colors::threads(&bytes).unwrap_or_default();
        let full_chart = threads.len() >= design.colors;
        let indexes = pec::pec_block(&bytes)
            .ok()
            .and_then(|p| p.get(49..49 + design.colors));
        let mut assigned = [None; pec::PALETTE.len()];
        let mut next = 0;
        let thread_labels = (0..design.colors)
            .map(|i| {
                let index = indexes.and_then(|entries| entries.get(i)).copied();
                let record = if full_chart {
                    Some(i)
                } else {
                    index.map(|index| {
                        *assigned[usize::from(index) % pec::PALETTE.len()].get_or_insert_with(
                            || {
                                let record = next;
                                next += 1;
                                record
                            },
                        )
                    })
                };
                let label = record
                    .and_then(|record| threads.get(record))
                    .map(thread_label)
                    .unwrap_or_default();
                if label.is_empty() {
                    index.map_or_else(String::new, |index| format!("Paleta PEC {index}"))
                } else {
                    label
                }
            })
            .collect();
        let (rgb_offsets, addendum) = if full_chart {
            let threads = &threads[..design.colors];
            (
                threads.iter().map(|t| t.rgb_offset).collect(),
                v6_addendum(&bytes, threads),
            )
        } else {
            (Vec::new(), None)
        };
        Self {
            design,
            thread_labels,
            original: Original {
                target,
                bytes: if full_chart { bytes } else { Vec::new() },
                rgb_offsets,
                addendum,
            },
        }
    }

    pub(crate) fn replacement_path(&self) -> Option<&Path> {
        self.original
            .target
            .as_ref()
            .filter(|_| !self.original.rgb_offsets.is_empty())
            .map(|(path, _)| path.as_path())
    }

    pub(crate) fn copy(&self, path: &Path, colors: &ColorOverrides) -> Result<()> {
        let data = if self.original.rgb_offsets.is_empty() {
            pes_writer::encode_recolored(&self.design, colors)?
        } else {
            self.patch(colors)?
        };
        pes_writer::write_new(path, &data)
    }

    pub(crate) fn replace(&self, colors: &ColorOverrides) -> Result<()> {
        let path = self
            .replacement_path()
            .ok_or("A substituição exige um PES com uma tabela RGB completa.")?;
        let original = &self.original;
        let (_, etag) = original
            .target
            .as_ref()
            .ok_or("Versão do arquivo indisponível.")?;
        let data = self.patch(colors)?;
        let _guard = crate::library::FAVORITE_PATHS_LOCK
            .lock()
            .map_err(|_| "Operação de arquivos interrompida.")?;
        let file = gio::File::for_path(path);
        let current = info(&file)?;
        if current.file_type() != gio::FileType::Regular
            || current.etag().as_deref() != Some(etag.as_str())
            || Design::source_bytes(path)? != original.bytes
        {
            return Err(
                "O arquivo foi alterado desde a abertura. Abra a matriz novamente para editar."
                    .into(),
            );
        }
        file.replace_contents(
            &data,
            Some(etag),
            false,
            gio::FileCreateFlags::NONE,
            gio::Cancellable::NONE,
        )?;
        Ok(())
    }

    fn patch(&self, colors: &ColorOverrides) -> Result<Vec<u8>> {
        let original = &self.original;
        let mut data = original.bytes.clone();
        for (&index, &color) in colors {
            let &offset = original
                .rgb_offsets
                .get(index)
                .ok_or("Bloco de cor inválido.")?;
            data[offset..offset + 3].copy_from_slice(&color.to_be_bytes()[1..]);
            if let Some(start) = original.addendum {
                let offset = start + index * 3;
                data[offset..offset + 3].copy_from_slice(&color.to_le_bytes()[..3]);
            }
        }
        let decoded = pec::decode_simulation(&data)?;
        if decoded.sequence.len() != self.design.sequence.len()
            || !decoded
                .sequence
                .iter()
                .zip(&self.design.sequence)
                .all(|(actual, before)| {
                    let mut expected = *before;
                    expected.color = effective_color(colors, expected.block, expected.color);
                    *actual == expected
                })
        {
            return Err("A tabela de cores não passou na verificação de pontos.".into());
        }
        Ok(data)
    }
}

fn thread_label(thread: &Thread<'_>) -> String {
    [
        thread.description,
        thread.catalogue,
        thread.brand,
        thread.chart,
    ]
    .into_iter()
    .map(|raw| {
        String::from_utf8_lossy(raw)
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
    })
    .filter_map(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
    .collect::<Vec<_>>()
    .join(" · ")
}

// Recognize the v6 addendum emitted by the existing writer before changing
// its redundant RGB bytes. Preserve any other trailing records verbatim.
fn v6_addendum(data: &[u8], threads: &[Thread<'_>]) -> Option<usize> {
    if data.get(..8)? != b"#PES0060" {
        return None;
    }
    let offset = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
    let pec = data.get(offset..)?;
    if pec.get(..3)? != b"LA:" || usize::from(*pec.get(48)?) + 1 != threads.len() {
        return None;
    }
    let block_len =
        u32::from_le_bytes([*pec.get(514)?, *pec.get(515)?, *pec.get(516)?, 0]) as usize;
    let table = offset.checked_add(512 + block_len + (threads.len() + 1) * 228)?;
    if data.get(table..table + threads.len() + 1)? != pec.get(48..49 + threads.len())? {
        return None;
    }
    let start = table + 128 + threads.len() * 144;
    let end = start + threads.len() * 3;
    if data.get(end..)? != [0, 0] {
        return None;
    }
    data.get(start..end)?
        .as_chunks::<3>()
        .0
        .iter()
        .zip(threads)
        .all(|(rgb, thread)| rgb.as_slice() == &thread.color.to_le_bytes()[..3])
        .then_some(start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{design_builder::Builder, pec::Command};
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    fn source() -> Design {
        let mut builder = Builder::new(0xaabbcc, crate::pec::DecodeMode::Simulation);
        builder.push(Command::Stitch, 24, 16, 0).unwrap();
        builder.push(Command::ColorChange, 0, 0, 0x123456).unwrap();
        builder.push(Command::Stitch, 30, -50, 0).unwrap();
        builder.finish(0).unwrap()
    }

    #[test]
    fn copy_and_replace_patch_only_the_expected_pes_color_records() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original.pes");
        let copy = dir.path().join("variante.pes");
        let old = pes_writer::encode(&source()).unwrap();
        fs::write(&file, &old).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let session = PaletteEdit::open(&file).unwrap();
        assert_eq!(session.replacement_path(), Some(file.as_path()));
        let colors = ColorOverrides::from([(1, 0xaabbcc)]);
        session.copy(&copy, &colors).unwrap();
        assert!(session.copy(&copy, &colors).is_err());
        assert!(session.copy(&file, &colors).is_err());
        assert_eq!(fs::read(&file).unwrap(), old);

        let updated = fs::read(&copy).unwrap();
        let original = &session.original;
        let offset = original.rgb_offsets[1];
        let addendum = original.addendum.unwrap() + 3;
        assert_eq!(&updated[offset..offset + 3], &[0xaa, 0xbb, 0xcc]);
        assert_eq!(&updated[addendum..addendum + 3], &[0xcc, 0xbb, 0xaa]);
        assert!(old.iter().zip(&updated).enumerate().all(|(i, (a, b))| {
            a == b || (offset..offset + 3).contains(&i) || (addendum..addendum + 3).contains(&i)
        }));
        session.replace(&colors).unwrap();
        assert_eq!(fs::read(&file).unwrap(), updated);
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(session.replace(&colors).is_err());
        let decoded = Design::read_simulation(&file).unwrap();
        assert_eq!(decoded.colors, 2);
        assert_eq!(decoded.sequence[2].color, 0xaabbcc);
    }

    #[test]
    fn changed_original_and_symlink_are_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original.pes");
        fs::write(&file, pes_writer::encode(&source()).unwrap()).unwrap();
        #[cfg(unix)]
        {
            let link = dir.path().join("atalho.pes");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert!(
                PaletteEdit::open(&link)
                    .unwrap()
                    .replacement_path()
                    .is_none()
            );
        }
        let session = PaletteEdit::open(&file).unwrap();
        let newer = b"arquivo alterado externamente";
        fs::write(&file, newer).unwrap();
        assert!(
            session
                .replace(&ColorOverrides::from([(0, 0xc0ffee)]))
                .is_err()
        );
        assert_eq!(fs::read(&file).unwrap(), newer);
    }

    #[test]
    fn files_without_rgb_tables_can_export_a_verified_pes_copy() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("original.exp");
        let copy = dir.path().join("teste.pes");
        let source = [24, 16, 0x80, 1, 0, 0, 30, 50];
        fs::write(&file, source).unwrap();
        let edit = PaletteEdit::open(&file).unwrap();
        assert!(edit.replacement_path().is_none());
        edit.copy(&copy, &ColorOverrides::from([(0, 0xaabbcc), (1, 0xaabbcc)]))
            .unwrap();
        let design = Design::read_simulation(&copy).unwrap();
        assert_eq!(design.colors, 2);
        assert!(design.sequence.iter().all(|step| step.color == 0xaabbcc));
        assert_eq!(fs::read(&file).unwrap(), source);
    }
}
