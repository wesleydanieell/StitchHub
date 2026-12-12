use crate::{
    pec::Design,
    stitch_steps::{ColorBlock, ColorOverrides, color_blocks, draw_sequence, effective_color, rgb},
};
use cairo::{Context, Format, ImageSurface, PdfSurface};
use gtk::{gio, prelude::*};
use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const WIDTH: i32 = 595;
const HEIGHT: i32 = 842;
const RESOLUTION: i32 = 2;

#[derive(Clone, Copy)]
pub(crate) enum OutputFormat {
    Pdf,
    Png,
    Jpg,
}

impl OutputFormat {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Png => "png",
            Self::Jpg => "jpg",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    Separate,
    Sheet { columns: usize },
    List,
}

pub(crate) fn export(
    sheets: &Document,
    destination: &Path,
    name: &str,
    format: OutputFormat,
    layout: Layout,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err("Informe um nome válido, sem barras.".into());
    }

    let target = match (format, layout) {
        (OutputFormat::Pdf, _) | (_, Layout::Sheet { .. } | Layout::List) => {
            destination.join(format!("{name}.{}", format.extension()))
        }
        _ => destination.join(name),
    };
    if target.symlink_metadata().is_ok() {
        return Err("Já existe uma exportação com esse nome.".into());
    }

    let total = sheets.len();
    let mut on_page = |page| {
        if progress(page, total) {
            Ok(())
        } else {
            Err("Exportação cancelada")
        }
    };
    match format {
        OutputFormat::Pdf => {
            let stage = tempfile::NamedTempFile::new_in(destination)?;
            let surface =
                PdfSurface::for_stream(f64::from(WIDTH), f64::from(HEIGHT), stage.reopen()?)?;
            surface.restrict(cairo::PdfVersion::_1_4)?;
            {
                let cr = Context::new(&surface)?;
                match layout {
                    Layout::Separate => {
                        for index in 0..total {
                            on_page(index)?;
                            sheets.draw(&cr, index)?;
                            cr.show_page()?;
                        }
                    }
                    _ => {
                        sheets.draw_consolidated(&cr, layout, &mut on_page)?;
                        cr.show_page()?;
                    }
                }
            }
            surface.finish_output_stream().map_err(|e| e.error)?;
            surface.status()?;
            stage.as_file().sync_all()?;
            on_page(total)?;
            stage.persist_noclobber(&target)?;
            Ok(target)
        }
        OutputFormat::Png | OutputFormat::Jpg if layout != Layout::Separate => {
            let mut stage = tempfile::NamedTempFile::new_in(destination)?;
            let surface =
                sheets.raster(4., |cr| sheets.draw_consolidated(cr, layout, &mut on_page))?;
            write_image(surface, format, stage.as_file_mut())?;
            on_page(total)?;
            stage.persist_noclobber(&target)?;
            Ok(target)
        }
        OutputFormat::Png | OutputFormat::Jpg => {
            let stage = tempfile::tempdir_in(destination)?;
            let digits = sheets.blocks.len().to_string().len().max(3);
            for index in 0..sheets.blocks.len() {
                on_page(index)?;
                let path = stage.path().join(format!(
                    "etapa-{:0digits$}.{}",
                    index + 1,
                    format.extension(),
                ));
                let surface = sheets.raster(f64::from(RESOLUTION), |cr| sheets.draw(cr, index))?;
                write_image(surface, format, File::create(path)?)?;
            }
            on_page(sheets.blocks.len())?;
            // Publish the whole sequence together, with exclusive destination creation.
            gio::File::for_path(stage.path()).move_(
                &gio::File::for_path(&target),
                gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE | gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                gio::Cancellable::NONE,
                None,
            )?;
            let _ = stage.keep();
            Ok(target)
        }
    }
}

pub(crate) struct Document {
    design: Arc<Design>,
    colors: ColorOverrides,
    title: String,
    bounds: (i32, i32, i32, i32),
    blocks: Vec<ColorBlock>,
}

impl Document {
    pub(crate) fn new(design: Arc<Design>, colors: ColorOverrides, title: String) -> Result<Self> {
        let blocks = color_blocks(&design.sequence)
            .into_iter()
            .filter(|block| block.stitches > 0)
            .collect::<Vec<_>>();
        if blocks.is_empty() {
            return Err("A matriz não contém etapas com pontos.".into());
        }
        let bounds = design.bounds();
        Ok(Self {
            design,
            colors,
            title,
            bounds,
            blocks,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.blocks.len()
    }

    pub(crate) fn step_color(&self, index: usize) -> u32 {
        let block = &self.blocks[index];
        effective_color(&self.colors, block.index, block.color)
    }

    pub(crate) fn preview(&self, layout: Layout, index: usize) -> Result<Vec<u8>> {
        let surface = self.raster(1.5, |cr| match layout {
            Layout::Separate => self.draw(cr, index),
            _ => self.draw_consolidated(cr, layout, &mut |_| Ok(())),
        })?;
        let mut png = Vec::new();
        surface.write_to_png(&mut png)?;
        Ok(png)
    }

    fn draw_consolidated(
        &self,
        cr: &Context,
        layout: Layout,
        on_step: &mut impl FnMut(usize) -> std::result::Result<(), &'static str>,
    ) -> Result<()> {
        cr.set_source_rgb(0.93, 0.94, 0.95);
        cr.paint()?;
        cr.set_source_rgb(0.12, 0.14, 0.17);
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(16.);
        cr.move_to(16., 27.);
        cr.show_text(&format!("Sequência de bordado · {} etapas", self.len()))?;

        match layout {
            Layout::List => self.draw_list(cr, on_step),
            Layout::Sheet { columns } => self.draw_sheet(cr, columns, on_step),
            Layout::Separate => unreachable!("Separate layout is rendered one step at a time"),
        }
    }

    fn draw_list(
        &self,
        cr: &Context,
        on_step: &mut impl FnMut(usize) -> std::result::Result<(), &'static str>,
    ) -> Result<()> {
        let (left, top, width) = (16., 42., f64::from(WIDTH) - 32.);
        let height = ((f64::from(HEIGHT) - top - 16.) / self.len() as f64).min(116.);
        let gap = (height * 0.13).min(6.);
        let line = (height * 0.29).min(13.);
        for (index, block) in self.blocks.iter().enumerate() {
            on_step(index)?;
            let y = top + index as f64 * height;
            let color = self.step_color(index);
            cr.set_source_rgb(1., 1., 1.);
            cr.rectangle(left, y, width, height - gap);
            cr.fill()?;
            rgb(cr, color);
            cr.rectangle(left + 9., y + (height - gap - line) / 2., line, line);
            cr.fill()?;
            cr.set_source_rgb(0.12, 0.14, 0.17);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
            cr.set_font_size(line);
            cr.move_to(left + 18. + line, y + (height - gap + line * 0.75) / 2.);
            cr.show_text(&format!(
                "Etapa {} · Bloco {} · #{color:06X} · {} pontos",
                index + 1,
                block.index + 1,
                block.stitches,
            ))?;
            self.draw_design(
                cr,
                index,
                (
                    left + width * 0.64,
                    y + gap,
                    width * 0.36 - 9.,
                    height - 3. * gap,
                ),
            )?;
        }
        Ok(())
    }

    fn draw_sheet(
        &self,
        cr: &Context,
        columns: usize,
        on_step: &mut impl FnMut(usize) -> std::result::Result<(), &'static str>,
    ) -> Result<()> {
        let columns = columns.clamp(1, self.len());
        let rows = self.len().div_ceil(columns);
        let (left, top) = (16., 40.);
        let (cell_w, cell_h) = (
            (f64::from(WIDTH) - 32.) / columns as f64,
            (f64::from(HEIGHT) - top - 16.) / rows as f64,
        );
        let gutter = 6f64.min(cell_w.min(cell_h) * 0.08);
        let scale =
            ((cell_w - gutter) / f64::from(WIDTH)).min((cell_h - gutter) / f64::from(HEIGHT));
        for index in 0..self.len() {
            on_step(index)?;
            let x =
                left + (index % columns) as f64 * cell_w + (cell_w - f64::from(WIDTH) * scale) / 2.;
            let y =
                top + (index / columns) as f64 * cell_h + (cell_h - f64::from(HEIGHT) * scale) / 2.;
            cr.save()?;
            cr.translate(x, y);
            cr.scale(scale, scale);
            cr.rectangle(0., 0., f64::from(WIDTH), f64::from(HEIGHT));
            cr.clip();
            let result = self.draw(cr, index);
            cr.restore()?;
            result?;
        }
        Ok(())
    }

    fn draw(&self, cr: &Context, index: usize) -> Result<()> {
        let block = &self.blocks[index];
        let color = self.step_color(index);
        cr.set_source_rgb(1., 1., 1.);
        cr.paint()?;

        cr.set_source_rgb(0.12, 0.14, 0.17);
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(20.);
        cr.move_to(32., 50.);
        cr.show_text(&format!("Etapa {} de {}", index + 1, self.blocks.len()))?;
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(13.);
        cr.move_to(32., 75.);
        let mut title = self
            .title
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>();
        if cr.text_extents(&title)?.x_advance() > f64::from(WIDTH - 64) {
            while cr.text_extents(&title)?.x_advance() > f64::from(WIDTH - 80) {
                title.pop();
            }
            title.push('…');
        }
        cr.show_text(&title)?;

        rgb(cr, color);
        cr.rectangle(32., 92., 22., 22.);
        cr.fill_preserve()?;
        cr.set_source_rgb(0.28, 0.30, 0.33);
        cr.set_line_width(1.);
        cr.stroke()?;
        cr.move_to(65., 107.);
        cr.show_text(&format!(
            "Bloco {}  ·  #{color:06X}  ·  {} pontos",
            block.index + 1,
            block.stitches
        ))?;
        cr.move_to(32., 140.);
        cr.show_text(if self.colors.is_empty() {
            "Somente os pontos desta etapa"
        } else {
            "Somente os pontos desta etapa · Paleta de teste"
        })?;

        self.draw_design(
            cr,
            index,
            (32., 164., f64::from(WIDTH - 64), f64::from(HEIGHT - 196)),
        )
    }

    fn draw_design(&self, cr: &Context, index: usize, rect: (f64, f64, f64, f64)) -> Result<()> {
        let (left_edge, top_edge, w, h) = rect;
        let block = &self.blocks[index];
        let color = self.step_color(index);
        cr.save()?;
        cr.set_source_rgb(0.953, 0.941, 0.910);
        cr.rectangle(left_edge, top_edge, w, h);
        cr.fill_preserve()?;
        cr.clip();
        let (left, top, right, bottom) = self.bounds;
        let pad = 28f64.min(w.min(h) * 0.2);
        let scale = ((w - pad) / f64::from(right.abs_diff(left).max(1)))
            .min((h - pad) / f64::from(bottom.abs_diff(top).max(1)));
        let cx = (f64::from(left) + f64::from(right)) / 2.;
        let cy = (f64::from(top) + f64::from(bottom)) / 2.;
        draw_sequence(
            cr,
            &self.design.sequence,
            block.start..block.end,
            |x, y| {
                (
                    left_edge + w / 2. + (f64::from(x) - cx) * scale,
                    top_edge + h / 2. + (f64::from(y) - cy) * scale,
                )
            },
            |_| color,
            false,
            1.4f64.min(w.min(h) * 0.07),
        );
        cr.restore()?;
        Ok(())
    }

    fn raster(
        &self,
        resolution: f64,
        draw: impl FnOnce(&Context) -> Result<()>,
    ) -> Result<ImageSurface> {
        let width = (f64::from(WIDTH) * resolution).round() as i32;
        let height = (f64::from(HEIGHT) * resolution).round() as i32;
        let surface = ImageSurface::create(Format::Rgb24, width, height)?;
        let cr = Context::new(&surface)?;
        cr.scale(resolution, resolution);
        draw(&cr)?;
        Ok(surface)
    }
}

fn write_image(
    mut surface: ImageSurface,
    format: OutputFormat,
    mut file: impl Write,
) -> Result<()> {
    let (width, height) = (surface.width(), surface.height());
    match format {
        OutputFormat::Png => surface.write_to_png(&mut file)?,
        OutputFormat::Jpg => {
            let stride = surface.stride() as usize;
            let data = surface.data()?;
            let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
            for row in data.chunks_exact(stride) {
                for &pixel in row[..width as usize * 4].as_chunks::<4>().0 {
                    let value = u32::from_ne_bytes(pixel);
                    rgb.extend_from_slice(&[(value >> 16) as u8, (value >> 8) as u8, value as u8]);
                }
            }
            jpeg_encoder::Encoder::new(&mut file, 93).encode(
                &rgb,
                width as u16,
                height as u16,
                jpeg_encoder::ColorType::Rgb,
            )?;
        }
        OutputFormat::Pdf => unreachable!("PDF uses a multipage surface"),
    }
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{design_builder::Builder, pec::Command};
    use std::fs;

    fn two_blocks_with_the_same_color() -> Design {
        let mut design = Builder::new(0x112233, crate::pec::DecodeMode::Simulation);
        design.push(Command::Stitch, 50, 0, 0).unwrap();
        design.push(Command::ColorChange, 0, 0, 0x112233).unwrap();
        design.push(Command::Jump, 0, 100, 0).unwrap();
        design.push(Command::Stitch, -50, 0, 0).unwrap();
        design.finish(0).unwrap()
    }

    #[test]
    fn step_render_colors_only_its_block_and_keeps_common_alignment() {
        let design = two_blocks_with_the_same_color();
        let sheets = Document::new(
            Arc::new(design),
            ColorOverrides::from([(1, 0xff0000)]),
            "Teste".into(),
        )
        .unwrap();
        let (w, h) = (WIDTH - 64, HEIGHT - 196);
        let (x, top, bottom) = (32 + w / 2, 178, 164 + h - 14);
        for index in 0..2 {
            let mut surface = ImageSurface::create(Format::Rgb24, WIDTH, HEIGHT).unwrap();
            sheets
                .draw(&Context::new(&surface).unwrap(), index)
                .unwrap();
            let stride = surface.stride() as usize;
            let pixels = surface.data().unwrap();
            let sample = |y| {
                let offset = y as usize * stride + x as usize * 4;
                u32::from_ne_bytes(pixels[offset..offset + 4].try_into().unwrap()) & 0xffffff
            };
            if index == 0 {
                assert!(sample(top) < 0x888888);
                assert!(sample(bottom) > 0xeeeeaa);
            } else {
                assert!(sample(top) > 0xeeeeaa);
                assert!(sample(bottom) & 0xff0000 >= 0xf30000);
                assert!(sample(bottom) & 0x00ffff < 0xc0c0);
            }
        }
        assert!(
            sheets
                .design
                .sequence
                .iter()
                .all(|step| step.color == 0x112233)
        );
    }

    #[test]
    fn consolidated_layout_publishes_exactly_one_file_in_each_format() {
        let folder = tempfile::tempdir().unwrap();
        let document = Document::new(
            Arc::new(two_blocks_with_the_same_color()),
            ColorOverrides::from([(1, 0xf01122)]),
            "Prancha".into(),
        )
        .unwrap();
        let layout = Layout::List;
        let preview = document.preview(layout, 0).unwrap();
        assert!(preview.starts_with(b"\x89PNG"));
        assert_ne!(preview, document.preview(Layout::Separate, 0).unwrap());
        assert_ne!(
            preview,
            document.preview(Layout::Sheet { columns: 2 }, 0).unwrap()
        );
        for (format, magic) in [
            (OutputFormat::Pdf, b"%PDF-".as_slice()),
            (OutputFormat::Png, b"\x89PNG".as_slice()),
            (OutputFormat::Jpg, b"\xff\xd8".as_slice()),
        ] {
            let mut progress = vec![];
            let path = export(
                &document,
                folder.path(),
                "guia",
                format,
                layout,
                |i, total| {
                    progress.push((i, total));
                    true
                },
            )
            .unwrap();
            assert!(path.is_file());
            let bytes = fs::read(path).unwrap();
            assert!(bytes.starts_with(magic));
            if matches!(format, OutputFormat::Pdf) {
                assert!(bytes.windows(b"/Count 1".len()).any(|w| w == b"/Count 1"));
            }
            assert_eq!(progress, [(0, 2), (1, 2), (2, 2)]);
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
    }

    #[test]
    fn produces_pdf_png_and_jpg_and_preserves_existing_outputs() {
        let folder = tempfile::tempdir().unwrap();
        let sheets = Document::new(
            Arc::new(two_blocks_with_the_same_color()),
            ColorOverrides::new(),
            "Teste".into(),
        )
        .unwrap();
        let mut progress = Vec::new();
        let pdf = export(
            &sheets,
            folder.path(),
            "guia",
            OutputFormat::Pdf,
            Layout::Separate,
            |i, n| {
                progress.push((i, n));
                true
            },
        )
        .unwrap();
        assert_eq!(progress, [(0, 2), (1, 2), (2, 2)]);
        let data = fs::read(pdf).unwrap();
        assert!(data.starts_with(b"%PDF-"));
        assert!(data.windows(b"/Count 2".len()).any(|w| w == b"/Count 2"));
        for (format, header) in [
            (OutputFormat::Png, &b"\x89PNG\r\n\x1a\n"[..]),
            (OutputFormat::Jpg, &b"\xff\xd8"[..]),
        ] {
            let name = format.extension();
            let images = export(
                &sheets,
                folder.path(),
                name,
                format,
                Layout::Separate,
                |_, _| true,
            )
            .unwrap();
            for index in 1..=2 {
                let bytes = fs::read(images.join(format!("etapa-{index:03}.{name}"))).unwrap();
                assert!(bytes.starts_with(header));
            }
            assert!(
                export(
                    &sheets,
                    folder.path(),
                    name,
                    format,
                    Layout::Separate,
                    |_, _| true
                )
                .is_err()
            );
            assert_eq!(fs::read_dir(images).unwrap().count(), 2);
        }

        assert!(
            export(
                &sheets,
                folder.path(),
                "guia",
                OutputFormat::Pdf,
                Layout::Separate,
                |_, _| true
            )
            .is_err()
        );
        assert_eq!(fs::read(folder.path().join("guia.pdf")).unwrap(), data);
        assert!(
            export(
                &sheets,
                folder.path(),
                "cancelado",
                OutputFormat::Png,
                Layout::Separate,
                |i, _| i == 0
            )
            .is_err()
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
    }
}
