// Rasterize only nearby thumbnails. GTK widgets and textures stay on
// the UI thread; the worker returns ordinary pixel buffers.
use super::{Ui, work};
use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf, glib};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const CACHE_CAPACITY: usize = 128;
const BATCH: usize = 12;

#[derive(Clone, PartialEq, Eq)]
struct Key {
    path: PathBuf,
    revision: Option<(i64, i64, i64)>,
    size: i32,
}

struct Slot {
    picture: glib::WeakRef<gtk::Picture>,
    key: Key,
    wanted: bool,
    loaded: bool,
    failed: bool,
    fade: Option<adw::TimedAnimation>,
    cancelled: Option<Arc<AtomicBool>>,
}

impl Slot {
    fn cancel(&self) {
        if let Some(flag) = &self.cancelled {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

pub(super) struct Pixels {
    width: i32,
    height: i32,
    stride: usize,
    alpha: bool,
    bytes: Vec<u8>,
}

pub(super) fn rasterize(svg: &str, size: i32) -> Option<Pixels> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let original = tree.size();
    let scale = size as f32 / original.width().max(original.height());
    let width = (original.width() * scale).round().max(1.) as u32;
    let height = (original.height() * scale).round().max(1.) as u32;
    let mut pixels = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    let mut bytes = pixels.take();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    Some(Pixels {
        width: width as i32,
        height: height as i32,
        stride: width as usize * 4,
        alpha: true,
        bytes,
    })
}

fn rasterize_design(design: &crate::pec::Design, size: i32) -> Option<Pixels> {
    use gtk::cairo;
    use std::f64::consts::PI;
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, size, size).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        let factor = f64::from(size) / 256.;
        cr.scale(factor, factor);
        cr.new_sub_path();
        for (x, y, start) in [
            (248., 8., -PI / 2.),
            (248., 248., 0.),
            (8., 248., PI / 2.),
            (8., 8., PI),
        ] {
            cr.arc(x, y, 8., start, start + PI / 2.);
        }
        cr.close_path();
        cr.set_source_rgb(243. / 255., 240. / 255., 232. / 255.);
        cr.fill().ok()?;
        let layout = design.preview_layout(false);
        // Match the existing SVG path coordinates after its two-decimal rounding.
        let point = |x, y| {
            let (x, y) = layout.point(x, y);
            ((x * 100.).round() / 100., (y * 100.).round() / 100.)
        };
        cr.set_line_width(1.1);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        for (color, path) in &design.paths {
            let Some((&(x, y), rest)) = path.split_first().filter(|(_, r)| !r.is_empty()) else {
                continue;
            };
            cr.set_source_rgb(
                f64::from((color >> 16) & 255) / 255.,
                f64::from((color >> 8) & 255) / 255.,
                f64::from(color & 255) / 255.,
            );
            let (x, y) = point(x, y);
            cr.move_to(x, y);
            for &(x, y) in rest {
                let (x, y) = point(x, y);
                cr.line_to(x, y);
            }
            cr.stroke().ok()?;
        }
    }
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let mut bytes = Vec::with_capacity(size as usize * size as usize * 4);
    for row in data.chunks_exact(stride).take(size as usize) {
        for pixel in row.as_chunks::<4>().0.iter().take(size as usize) {
            let argb = u32::from_ne_bytes(*pixel);
            let a = argb >> 24;
            let straight = |shift: u32| {
                let channel = (argb >> shift) & 255;
                match a {
                    0 => 0,
                    255 => channel as u8,
                    _ => ((channel * 255 + a / 2) / a).min(255) as u8,
                }
            };
            bytes.extend_from_slice(&[straight(16), straight(8), straight(0), a as u8]);
        }
    }
    Some(Pixels {
        width: size,
        height: size,
        stride: size as usize * 4,
        alpha: true,
        bytes,
    })
}

impl Pixels {
    pub(super) fn pixbuf(self) -> gdk_pixbuf::Pixbuf {
        gdk_pixbuf::Pixbuf::from_bytes(
            &glib::Bytes::from_owned(self.bytes),
            gdk_pixbuf::Colorspace::Rgb,
            self.alpha,
            8,
            self.width,
            self.height,
            self.stride as i32,
        )
    }

    pub(super) fn texture(self) -> gdk::Texture {
        let format = if self.alpha {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        };
        gdk::MemoryTexture::new(
            self.width,
            self.height,
            format,
            &glib::Bytes::from_owned(self.bytes),
            self.stride,
        )
        .upcast()
    }
}

#[derive(Default)]
struct Cache(VecDeque<(Key, gdk::Texture)>);

impl Cache {
    fn get(&mut self, key: &Key) -> Option<gdk::Texture> {
        let index = self.0.iter().position(|(k, _)| k == key)?;
        let entry = self.0.remove(index)?;
        let texture = entry.1.clone();
        self.0.push_back(entry);
        Some(texture)
    }
    fn put(&mut self, key: Key, texture: gdk::Texture) {
        if key.revision.is_none() {
            return;
        }
        if let Some(index) = self.0.iter().position(|(k, _)| *k == key) {
            self.0.remove(index);
        }
        self.0.push_back((key, texture));
        if self.0.len() > CACHE_CAPACITY {
            self.0.pop_front();
        }
    }
}

#[derive(Default)]
pub(super) struct Thumbnails {
    slots: Vec<Slot>,
    cache: Cache,
    generation: u64,
    working: bool,
    dirty: bool,
    viewport: Option<(f64, f64, i32, i32, i32)>,
}

impl Thumbnails {
    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        for slot in &mut self.slots {
            slot.cancel();
            if let Some(fade) = slot.fade.take() {
                fade.skip();
            }
        }
        self.slots.clear();
        self.dirty = true;
    }

    pub fn add(&mut self, e: &crate::library::Entry, size: i32) -> gtk::Overlay {
        // Keep the layout size in logical pixels, even when the texture uses
        // more device pixels than the widget occupies on a scaled display.
        let frame = gtk::Overlay::new();
        let placeholder = gtk::Image::from_icon_name("text-x-generic-symbolic");
        placeholder.set_pixel_size((size / 3).min(48));
        placeholder.set_size_request(size, size);
        frame.set_child(Some(&placeholder));
        let picture = super::picture(None, size);
        frame.add_overlay(&picture);
        frame.set_measure_overlay(&picture, false);
        self.dirty = true;
        self.slots.push(Slot {
            picture: picture.downgrade(),
            key: Key {
                path: e.path.clone(),
                revision: e.revision,
                size: size * picture.scale_factor().max(1),
            },
            wanted: false,
            loaded: false,
            failed: false,
            fade: None,
            cancelled: None,
        });
        frame
    }

    fn update(&mut self, ui: &Ui, scroll: &gtk::ScrolledWindow) {
        if ui.file_drag_active.get() {
            return;
        }
        let adjustment = scroll.vadjustment();
        let viewport = (
            adjustment.value(),
            adjustment.upper(),
            scroll.width(),
            scroll.height(),
            scroll.scale_factor(),
        );
        if viewport.3 <= 0 || (!self.dirty && self.viewport == Some(viewport)) {
            return;
        }
        self.viewport = Some(viewport);
        self.dirty = false;
        if !self.working {
            self.slots.retain_mut(|slot| {
                let attached = slot
                    .picture
                    .upgrade()
                    .is_some_and(|p| p.is_ancestor(&ui.grid));
                if !attached && let Some(fade) = slot.fade.take() {
                    fade.skip();
                }
                attached
            });
        }
        let height = viewport.3 as f32;
        let mut jobs = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let Some(picture) = slot.picture.upgrade() else {
                slot.wanted = false;
                slot.cancel();
                continue;
            };
            let bounds = if picture.is_ancestor(&ui.grid) {
                picture.compute_bounds(scroll).filter(|b| {
                    b.height() > 0. && b.y() + b.height() > -height * 0.5 && b.y() < height * 1.5
                })
            } else {
                None
            };
            slot.wanted = bounds.is_some();
            let Some(bounds) = bounds else {
                slot.cancel();
                if slot.loaded {
                    if let Some(fade) = slot.fade.take() {
                        fade.skip();
                    }
                    picture.set_paintable(None::<&gdk::Paintable>);
                    slot.loaded = false;
                }
                continue;
            };
            let size = picture.width().min(picture.height()).max(1) * picture.scale_factor().max(1);
            if slot.key.size != size {
                slot.cancel();
                slot.key.size = size;
                slot.loaded = false;
                slot.failed = false;
            }
            if slot.loaded || slot.failed {
                continue;
            }
            if let Some(texture) = self.cache.get(&slot.key) {
                picture.set_paintable(Some(&texture));
                slot.loaded = true;
            } else if !self.working {
                // Prefer visible thumbnails to speculative work outside the viewport.
                let visible = bounds.y() < height && bounds.y() + bounds.height() > 0.;
                let distance = (bounds.y() + bounds.height() * 0.5 - height * 0.5).abs();
                jobs.push((!visible, distance, index));
            }
        }
        if jobs.is_empty() {
            return;
        }
        jobs.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        let jobs = jobs
            .into_iter()
            .take(BATCH)
            .map(|(_, _, index)| {
                let slot = &mut self.slots[index];
                let cancelled = Arc::new(AtomicBool::new(false));
                slot.cancelled = Some(cancelled.clone());
                (index, slot.key.clone(), cancelled)
            })
            .collect::<Vec<_>>();
        self.working = true;
        let generation = self.generation;
        let manager = ui.thumbnails.clone();
        let active = ui.file_drag_active.clone();
        work(
            move || {
                Ok(jobs
                    .into_iter()
                    .filter_map(|(index, key, cancelled)| {
                        if cancelled.load(Ordering::Relaxed) {
                            return None;
                        }
                        let pixels = crate::library::thumbnail_design(&key.path, key.revision)
                            .and_then(|design| {
                                (!cancelled.load(Ordering::Relaxed))
                                    .then(|| rasterize_design(&design, key.size))
                                    .flatten()
                            });
                        (!cancelled.load(Ordering::Relaxed)).then_some((index, key, pixels))
                    })
                    .collect::<Vec<_>>())
            },
            move |out| {
                let mut manager = manager.borrow_mut();
                manager.working = false;
                manager.dirty = true;
                if manager.generation != generation {
                    return;
                }
                if let Ok(rows) = out {
                    for (index, key, pixels) in rows {
                        let Some(slot) = manager.slots.get_mut(index) else {
                            continue;
                        };
                        if slot.key != key
                            || slot
                                .cancelled
                                .as_ref()
                                .is_some_and(|flag| flag.load(Ordering::Relaxed))
                        {
                            continue;
                        }
                        if let Some(pixels) = pixels {
                            let texture = pixels.texture();
                            if !active.get()
                                && slot.wanted
                                && let Some(picture) = slot.picture.upgrade()
                            {
                                picture.set_paintable(Some(&texture));
                                slot.loaded = true;
                                slot.fade = Some(super::fade_in(&picture));
                            }
                            manager.cache.put(key, texture);
                        } else {
                            slot.failed = true;
                        }
                    }
                }
                for slot in &mut manager.slots {
                    slot.cancelled = None;
                }
            },
        );
    }
}

pub(super) fn start(ui: &Ui, scroll: &gtk::ScrolledWindow) {
    let ui = ui.clone();
    let scroll = scroll.downgrade();
    glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
        let Some(scroll) = scroll.upgrade().filter(|_| ui.window.is_visible()) else {
            return glib::ControlFlow::Break;
        };
        ui.thumbnails.borrow_mut().update(&ui, &scroll);
        glib::ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resetting_thumbnails_cancels_pending_work() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut manager = Thumbnails::default();
        manager.slots.push(Slot {
            picture: glib::WeakRef::new(),
            key: Key {
                path: "sample.pes".into(),
                revision: None,
                size: 124,
            },
            wanted: true,
            loaded: false,
            failed: false,
            fade: None,
            cancelled: Some(cancelled.clone()),
        });
        manager.reset();
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(manager.slots.is_empty());
        assert!(manager.dirty);
    }

    #[test]
    fn direct_thumbnails_match_svg_layout_and_colors() {
        let design = crate::pec::Design {
            width: 100,
            height: 200,
            colors: 2,
            custom_colors: 2,
            stitches: 4,
            jumps: 1,
            trims: 0,
            paths: vec![
                (0x123456, vec![(0, 0), (40, 120), (100, 30)]),
                (0xc01c28, vec![(-50, 20), (50, 200), (60, 50)]),
            ],
            sequence: vec![],
        };
        for size in [56, 124, 264] {
            let reference = rasterize(&design.svg(), size).unwrap();
            let actual = rasterize_design(&design, size).unwrap();
            assert_eq!(
                (actual.width, actual.height, actual.alpha),
                (size, size, true)
            );
            let mut deviation = 0u64;
            let mut pixels = 0u64;
            for (a, b) in reference
                .bytes
                .chunks(reference.stride)
                .zip(actual.bytes.chunks(actual.stride))
            {
                for (a, b) in a
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(b.as_chunks::<4>().0.iter())
                    .take(size as usize)
                {
                    deviation +=
                        u64::from(a.iter().zip(b).map(|(&x, &y)| x.abs_diff(y)).max().unwrap());
                    pixels += 1;
                }
            }
            assert_eq!(pixels, (size * size) as u64);
            assert!(
                deviation < pixels,
                "mean per-pixel channel deviation must be below 1"
            );
        }
    }

    #[test]
    fn rectangular_svg_keeps_its_aspect_ratio() {
        let image = rasterize(r#"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120"><rect width="240" height="120" fill="red"/></svg>"#, 1024).unwrap();
        assert_eq!((image.width, image.height), (1024, 512));
    }

    #[test]
    fn rasterization_produces_sized_pixels_and_rejects_invalid_svg() {
        let image = rasterize(r#"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256"><rect width="256" height="256" fill="red"/></svg>"#, 56).unwrap();
        assert_eq!((image.width, image.height), (56, 56));
        assert!(image.bytes.len() >= image.stride * 55 + 56 * 3);
        assert_eq!(&image.bytes[..3], &[255, 0, 0]);
        assert!(rasterize("invalid", 56).is_none());
    }
}
