// Rasterize only nearby thumbnails. GTK widgets and textures stay on
// the UI thread; the worker returns ordinary pixel buffers.
use super::{Ui, work};
use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf, glib};
use std::{collections::VecDeque, path::PathBuf};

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
}

pub(super) struct Pixels {
    width: i32,
    height: i32,
    stride: usize,
    alpha: bool,
    bytes: Vec<u8>,
}

pub(super) fn rasterize(svg: &str, size: i32) -> Option<Pixels> {
    let loader = gdk_pixbuf::PixbufLoader::with_type("svg").ok()?;
    loader.connect_size_prepared(move |loader, width, height| {
        if width > 0 && height > 0 {
            let scale = f64::from(size) / f64::from(width.max(height));
            loader.set_size(
                (f64::from(width) * scale).round().max(1.) as i32,
                (f64::from(height) * scale).round().max(1.) as i32,
            );
        }
    });
    let written = loader.write(svg.as_bytes()).is_ok();
    if loader.close().is_err() || !written {
        return None;
    }
    let pixbuf = loader.pixbuf()?;
    Some(Pixels {
        width: pixbuf.width(),
        height: pixbuf.height(),
        stride: pixbuf.rowstride() as usize,
        alpha: pixbuf.has_alpha(),
        bytes: pixbuf.read_pixel_bytes().as_ref().to_vec(),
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
    viewport: Option<(f64, f64, i32, i32)>,
}

impl Thumbnails {
    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        for slot in &mut self.slots {
            if let Some(fade) = slot.fade.take() {
                fade.skip();
            }
        }
        self.slots.clear();
        self.dirty = true;
    }

    pub fn add(&mut self, e: &crate::library::Entry, size: i32) -> gtk::Picture {
        let picture = super::picture(None, size);
        self.dirty = true;
        self.slots.push(Slot {
            picture: picture.downgrade(),
            key: Key {
                path: e.path.clone(),
                revision: e.revision,
                size,
            },
            wanted: false,
            loaded: false,
            failed: false,
            fade: None,
        });
        picture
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
                continue;
            };
            slot.wanted = picture.is_ancestor(&ui.grid)
                && picture.compute_bounds(scroll).is_some_and(|b| {
                    b.height() > 0. && b.y() + b.height() > -height * 0.5 && b.y() < height * 1.5
                });
            if !slot.wanted {
                if slot.loaded {
                    if let Some(fade) = slot.fade.take() {
                        fade.skip();
                    }
                    picture.set_paintable(None::<&gdk::Paintable>);
                    slot.loaded = false;
                }
                continue;
            }
            if slot.loaded || slot.failed {
                continue;
            }
            if let Some(texture) = self.cache.get(&slot.key) {
                picture.set_paintable(Some(&texture));
                slot.loaded = true;
            } else if !self.working && jobs.len() < BATCH {
                jobs.push((index, slot.key.clone()));
            }
        }
        if jobs.is_empty() {
            return;
        }
        self.working = true;
        let generation = self.generation;
        let manager = ui.thumbnails.clone();
        let active = ui.file_drag_active.clone();
        work(
            move || {
                Ok(jobs
                    .into_iter()
                    .map(|(index, key)| {
                        let pixels = crate::library::thumbnail_svg(&key.path, key.revision)
                            .and_then(|svg| rasterize(&svg, key.size));
                        (index, pixels)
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
                    for (index, pixels) in rows {
                        let Some(slot) = manager.slots.get_mut(index) else {
                            continue;
                        };
                        if let Some(pixels) = pixels {
                            let texture = pixels.texture();
                            let key = slot.key.clone();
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
