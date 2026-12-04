use super::{icon, label};
use crate::{
    hoops::{Fit, Hoop},
    pec::{Command, Design, Step},
};
use adw::prelude::*;
use gtk::{cairo, glib};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy)]
struct View {
    scale: f64,
    cx: f64,
    cy: f64,
    ox: f64,
    oy: f64,
    hoop: Option<(f64, f64, Fit)>,
}

#[derive(Clone, Copy)]
struct Geometry {
    cx: f64,
    cy: f64,
    width: u32,
    height: u32,
}

impl Geometry {
    fn new(design: &Design) -> Self {
        let (l, t, r, b) = design.bounds();
        Self {
            cx: (f64::from(l) + f64::from(r)) / 2.,
            cy: (f64::from(t) + f64::from(b)) / 2.,
            width: u32::from(design.width).max(r.abs_diff(l)),
            height: u32::from(design.height).max(b.abs_diff(t)),
        }
    }
}

impl View {
    fn new(
        geometry: Geometry,
        preset: u32,
        width: i32,
        height: i32,
        camera: super::viewport::Camera,
        hoops: &[Hoop],
    ) -> Self {
        let (w, h) = (geometry.width, geometry.height);
        let hoop = preset.checked_sub(1).and_then(|i| hoops.get(i as usize));
        let (dw, dh) = hoop.map_or((w, h), |h0| (w.max(h0.width), h.max(h0.height)));
        let scale = ((f64::from(width) - 28.).max(1.) / f64::from(dw.max(1)))
            .min((f64::from(height) - 28.).max(1.) / f64::from(dh.max(1)))
            * camera.zoom;
        Self {
            scale,
            cx: geometry.cx,
            cy: geometry.cy,
            ox: f64::from(width) * (0.5 + camera.x),
            oy: f64::from(height) * (0.5 + camera.y),
            hoop: hoop.map(|h0| {
                (
                    f64::from(h0.width) * scale,
                    f64::from(h0.height) * scale,
                    h0.fit(w, h),
                )
            }),
        }
    }
    fn point(self, x: i32, y: i32) -> (f64, f64) {
        (
            self.ox + (f64::from(x) - self.cx) * self.scale,
            self.oy + (f64::from(y) - self.cy) * self.scale,
        )
    }
    fn background(self, cr: &cairo::Context) {
        cr.set_source_rgb(0.824, 0.816, 0.796);
        let _ = cr.paint();
        cr.set_source_rgb(0.953, 0.941, 0.910);
        if let Some((w, h, _)) = self.hoop {
            cr.rectangle(self.ox - w / 2., self.oy - h / 2., w, h);
            let _ = cr.fill();
        } else {
            let _ = cr.paint();
        }
    }
    fn boundary(self, cr: &cairo::Context) {
        if let Some((w, h, fit)) = self.hoop {
            let (r, g, b) = if fit == Fit::Fits {
                (0.149, 0.455, 0.306)
            } else {
                (0.753, 0.110, 0.157)
            };
            cr.rectangle(self.ox - w / 2., self.oy - h / 2., w, h);
            cr.set_source_rgba(r, g, b, 0.20);
            cr.set_line_width(7.);
            let _ = cr.stroke_preserve();
            cr.set_source_rgb(1., 1., 1.);
            cr.set_line_width(3.5);
            let _ = cr.stroke_preserve();
            cr.set_source_rgb(r, g, b);
            cr.set_line_width(2.);
            cr.set_dash(&[6., 2.], 0.);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.);
        }
    }
}

fn rgb(cr: &cairo::Context, color: u32) {
    cr.set_source_rgb(
        f64::from((color >> 16) & 255) / 255.,
        f64::from((color >> 8) & 255) / 255.,
        f64::from(color & 255) / 255.,
    );
}

struct Raster {
    surface: cairo::ImageSurface,
    key: (i32, i32, u32, bool),
    rendered: usize,
    view: View,
    camera: super::viewport::Camera,
}

impl Raster {
    fn advance(&mut self, sequence: &[Step], end: usize, view: View, travel: bool) {
        if self.rendered == end {
            return;
        }
        let Ok(cr) = cairo::Context::new(&self.surface) else {
            return;
        };
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        let mut previous = self
            .rendered
            .checked_sub(1)
            .and_then(|i| sequence.get(i))
            .map_or((0, 0), |s| (s.x, s.y));
        // Stroke contiguous runs together rather than once per stitch.
        let mut thread = None;
        for (index, step) in sequence[self.rendered..end].iter().enumerate() {
            let from = view.point(previous.0, previous.1);
            let to = view.point(step.x, step.y);
            if step.command == Command::Stitch {
                if thread != Some(step.color) || index % 4096 == 0 {
                    if thread.is_some() {
                        let _ = cr.stroke();
                    }
                    rgb(&cr, step.color);
                    cr.set_line_width(1.1);
                    cr.move_to(from.0, from.1);
                    thread = Some(step.color);
                }
                cr.line_to(to.0, to.1);
            } else {
                if thread.take().is_some() {
                    let _ = cr.stroke();
                }
                if travel && matches!(step.command, Command::Jump | Command::Trim) {
                    cr.set_source_rgba(0.35, 0.35, 0.35, 0.65);
                    cr.set_line_width(0.8);
                    cr.set_dash(&[3., 3.], 0.);
                    cr.move_to(from.0, from.1);
                    cr.line_to(to.0, to.1);
                    let _ = cr.stroke();
                    cr.set_dash(&[], 0.);
                    if step.command == Command::Trim {
                        cr.set_source_rgb(0.75, 0.11, 0.16);
                        cr.set_line_width(1.5);
                        cr.move_to(from.0 - 3., from.1 - 3.);
                        cr.line_to(from.0 + 3., from.1 + 3.);
                        cr.move_to(from.0 - 3., from.1 + 3.);
                        cr.line_to(from.0 + 3., from.1 - 3.);
                        let _ = cr.stroke();
                    }
                }
            }
            previous = (step.x, step.y);
        }
        if thread.is_some() {
            let _ = cr.stroke();
        }
        self.rendered = end;
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ColorBlock {
    start: usize,
    color: u32,
    stitches: usize,
}
fn color_blocks(sequence: &[Step]) -> Vec<ColorBlock> {
    let mut blocks = Vec::<ColorBlock>::new();
    let mut previous = None;
    for (i, step) in sequence.iter().enumerate() {
        if previous != Some(step.block) {
            blocks.push(ColorBlock {
                start: if step.command == Command::ColorChange {
                    i + 1
                } else {
                    i
                },
                color: step.color,
                stitches: 0,
            });
            previous = Some(step.block);
        }
        if step.command == Command::Stitch {
            blocks.last_mut().unwrap().stitches += 1;
        }
    }
    blocks
}
fn active_block(blocks: &[ColorBlock], position: usize) -> usize {
    blocks
        .partition_point(|b| b.start <= position)
        .saturating_sub(1)
}
// Keep fractional commands across frames. Cap catch-up after stalls so
// a single delayed frame cannot trigger an unbounded drawing batch.
#[derive(Default)]
struct PlaybackClock {
    previous: Option<i64>,
    remainder: u64,
}

impl PlaybackClock {
    fn advance(&mut self, now: i64, rate: u64) -> usize {
        let elapsed = self
            .previous
            .replace(now)
            .map_or(0, |previous| now.saturating_sub(previous).clamp(0, 100_000))
            as u64;
        let units = elapsed * rate + self.remainder;
        self.remainder = units % 1_000_000;
        (units / 1_000_000) as usize
    }
}

pub(super) fn build(
    design: Design,
    picker: &gtk::DropDown,
    hoops: Vec<Hoop>,
    expanded: bool,
) -> (gtk::Box, impl Fn() + use<>) {
    let panel = gtk::Box::new(gtk::Orientation::Vertical, 7);
    let geometry = Geometry::new(&design);
    let design = Rc::new(design);
    let total = design.sequence.len();
    // Camera changes rebuild the stitch raster; keep zoom direct here.
    let (viewport, canvas) = super::viewport::Viewport::new(false, expanded);
    let area = viewport.area().clone();
    let camera = viewport.state();
    canvas.set_vexpand(expanded);
    panel.set_vexpand(expanded);
    panel.append(&canvas);
    let progress =
        gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., total.max(1) as f64, 1.);
    progress.set_draw_value(false);
    progress.set_hexpand(true);
    progress.set_sensitive(total > 0);
    progress.set_tooltip_text(Some("Posição na sequência de bordado"));
    panel.append(&progress);
    let status = label("", "dim-label");
    status.set_wrap(true);
    panel.append(&status);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 3);

    let reset = icon("media-skip-backward-symbolic", "Voltar ao início");
    let play = icon("media-playback-start-symbolic", "Reproduzir simulação");
    let back = icon("go-previous-symbolic", "Comando anterior");
    let next = icon("go-next-symbolic", "Próximo comando");
    for button in [&reset, &back, &play, &next] {
        button.add_css_class("flat");
        button.set_sensitive(total > 0);
        controls.append(button);
    }
    let speed = gtk::DropDown::from_strings(&["100/s", "500/s", "2.000/s", "10.000/s"]);
    speed.set_selected(1);
    speed.set_tooltip_text(Some(
        "Velocidade de comandos por segundo (visual, não tempo de produção)",
    ));
    play.remove_css_class("flat");
    play.add_css_class("suggested-action");
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    controls.append(&spacer);
    controls.append(&speed);
    panel.append(&controls);
    let options = gtk::Box::new(gtk::Orientation::Vertical, 6);
    options.set_margin_top(8);
    options.set_margin_bottom(8);
    options.set_margin_start(8);
    options.set_margin_end(8);
    let travel = gtk::CheckButton::with_label("Mostrar saltos e cortes");

    let blocks = Rc::new(color_blocks(&design.sequence));
    let block_names = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| format!("{} · {} pontos", i + 1, b.stitches))
        .collect::<Vec<_>>();
    let names = block_names.iter().map(String::as_str).collect::<Vec<_>>();
    let color_picker = gtk::DropDown::from_strings(&names);
    color_picker.set_hexpand(true);
    color_picker.set_sensitive(!blocks.is_empty());
    color_picker.set_tooltip_text(Some("Ir ao início do bloco de cor"));
    let swatch = gtk::DrawingArea::new();
    swatch.set_content_width(18);
    swatch.set_content_height(18);
    swatch.set_valign(gtk::Align::Center);
    let block_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    block_row.append(&label("Cor", "dim-label"));
    block_row.append(&swatch);
    block_row.append(&color_picker);
    options.append(&travel);
    let settings = gtk::MenuButton::new();
    settings.set_icon_name("view-more-symbolic");
    settings.set_tooltip_text(Some("Opções da simulação"));
    settings.update_property(&[gtk::accessible::Property::Label("Opções da simulação")]);
    settings.add_css_class("flat");
    let popover = gtk::Popover::new();
    popover.set_child(Some(&options));
    settings.set_popover(Some(&popover));
    block_row.append(&settings);
    panel.append(&block_row);
    let synchronizing = Rc::new(Cell::new(false));
    {
        let blocks = blocks.clone();
        let picker = color_picker.downgrade();
        swatch.set_draw_func(move |_, cr, w, h| {
            if let Some(picker) = picker.upgrade()
                && let Some(b) = blocks.get(picker.selected() as usize)
            {
                rgb(cr, b.color);
                cr.rectangle(1., 1., f64::from(w) - 2., f64::from(h) - 2.);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(0.5, 0.5, 0.5, 0.8);
                cr.set_line_width(1.);
                let _ = cr.stroke();
            }
        });
    }
    let position = Rc::new(Cell::new(0usize));
    let playing = Rc::new(Cell::new(false));
    let cache = Rc::new(RefCell::new(None::<Raster>));
    let preset = Rc::new(Cell::new(picker.selected()));
    let show_travel = Rc::new(Cell::new(false));
    {
        let preset = preset.clone();
        let area = area.downgrade();
        picker.connect_selected_notify(move |p| {
            preset.set(p.selected());
            if let Some(area) = area.upgrade() {
                area.queue_draw();
            }
        });
    }
    {
        let area = area.downgrade();
        let show_travel = show_travel.clone();
        travel.connect_toggled(move |b| {
            show_travel.set(b.is_active());
            if let Some(area) = area.upgrade() {
                area.queue_draw();
            }
        });
    }
    {
        let design = design.clone();
        let position = position.clone();
        area.set_draw_func(move |_, cr, w, h| {
            if w <= 0 || h <= 0 {
                return;
            }
            let key = (w, h, preset.get(), show_travel.get());
            let camera = camera.get();
            let end = position.get().min(design.sequence.len());
            let mut cache = cache.borrow_mut();
            if cache
                .as_ref()
                .is_none_or(|r| r.key != key || r.rendered > end || r.camera != camera)
            {
                let Ok(surface) = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h) else {
                    return;
                };
                *cache = Some(Raster {
                    surface,
                    key,
                    rendered: 0,
                    view: View::new(geometry, key.2, w, h, camera, &hoops),
                    camera,
                });
            }
            let raster = cache.as_mut().unwrap();
            let view = raster.view;
            raster.advance(&design.sequence, end, view, key.3);
            let _ = cr.save();
            super::viewport::clip_canvas(cr, w, h);
            view.background(cr);
            if cr.set_source_surface(&raster.surface, 0., 0.).is_ok() {
                let _ = cr.paint();
            }
            view.boundary(cr);
            if let Some(step) = end.checked_sub(1).and_then(|i| design.sequence.get(i)) {
                let (x, y) = view.point(step.x, step.y);
                cr.arc(x, y, 3.5, 0., std::f64::consts::TAU);
                cr.set_source_rgb(1., 1., 1.);
                let _ = cr.fill_preserve();
                cr.set_source_rgb(0.15, 0.15, 0.15);
                cr.set_line_width(1.2);
                let _ = cr.stroke();
            }
            let _ = cr.restore();
        });
    }
    {
        let design = design.clone();
        let position = position.clone();
        let area = area.downgrade();
        let status = status.clone();
        let playing = playing.clone();
        let play = play.downgrade();
        progress.connect_value_changed(move |s| {
            let index = (s.value() as usize).min(total);
            position.set(index);
            let detail = index
                .checked_sub(1)
                .and_then(|i| design.sequence.get(i))
                .map_or("Início".into(), |step| {
                    let command = match step.command {
                        Command::Stitch => "Ponto",
                        Command::Jump => "Salto",
                        Command::Trim => "Corte",
                        Command::ColorChange => "Troca de cor",
                        Command::Stop => "Parada",
                    };
                    format!("{command} · Cor {}", step.block + 1)
                });
            status.set_text(&format!("{index} / {total} comandos · {detail}"));
            if let Some(area) = area.upgrade() {
                area.queue_draw();
            }
            if index == total {
                playing.set(false);
                if let Some(play) = play.upgrade() {
                    play.set_icon_name("media-playback-start-symbolic");
                }
            }
        });
    }
    {
        let progress = progress.downgrade();
        let playing = playing.clone();
        let play = play.downgrade();
        let blocks = blocks.clone();
        let syncing = synchronizing.clone();
        let swatch = swatch.downgrade();
        color_picker.connect_selected_notify(move |p| {
            if let Some(swatch) = swatch.upgrade() {
                swatch.queue_draw();
            }
            if syncing.get() {
                return;
            }
            if let Some(block) = blocks.get(p.selected() as usize) {
                playing.set(false);
                if let Some(play) = play.upgrade() {
                    play.set_icon_name("media-playback-start-symbolic");
                }
                if let Some(progress) = progress.upgrade() {
                    progress.set_value(block.start as f64);
                }
            }
        });
    }
    {
        let picker = color_picker.downgrade();
        let blocks = blocks.clone();
        let syncing = synchronizing.clone();
        progress.connect_value_changed(move |s| {
            if let Some(p) = picker.upgrade() {
                syncing.set(true);
                p.set_selected(active_block(&blocks, s.value() as usize) as u32);
                syncing.set(false);
            }
        });
    }
    status.set_text(&format!("0 / {total} comandos · Início"));
    for (button, delta) in [(&reset, 0), (&back, -1), (&next, 1)] {
        let progress = progress.downgrade();
        let playing = playing.clone();
        let play = play.downgrade();
        button.connect_clicked(move |_| {
            playing.set(false);
            if let Some(play) = play.upgrade() {
                play.set_icon_name("media-playback-start-symbolic");
            }
            if let Some(s) = progress.upgrade() {
                s.set_value(if delta == 0 {
                    0.
                } else {
                    (s.value() + f64::from(delta)).clamp(0., total as f64)
                });
            }
        });
    }
    {
        let progress = progress.downgrade();
        let playing = playing.clone();
        let speed = speed.downgrade();
        let panel = panel.downgrade();
        let generation = Rc::new(Cell::new(0u64));
        if let Some(panel) = panel.upgrade() {
            let playing = playing.clone();
            let generation = generation.clone();
            let play = play.downgrade();
            panel.connect_unmap(move |_| {
                playing.set(false);
                generation.set(generation.get().wrapping_add(1));
                if let Some(button) = play.upgrade() {
                    button.set_icon_name("media-playback-start-symbolic");
                }
            });
        }
        play.connect_clicked(move |button| {
            let request = generation.get().wrapping_add(1);
            generation.set(request);
            if playing.replace(!playing.get()) {
                button.set_icon_name("media-playback-start-symbolic");
                return;
            }
            let (Some(slider), Some(panel)) = (progress.upgrade(), panel.upgrade()) else {
                playing.set(false);
                return;
            };
            if slider.value() >= total as f64 {
                slider.set_value(0.);
            }
            button.set_icon_name("media-playback-pause-symbolic");
            let playing = playing.clone();
            let progress = progress.clone();
            let speed = speed.clone();
            let generation = generation.clone();
            let clock = RefCell::new(PlaybackClock::default());
            panel.add_tick_callback(move |_, frame| {
                if !playing.get() || generation.get() != request {
                    return glib::ControlFlow::Break;
                }
                let (Some(slider), Some(speed)) = (progress.upgrade(), speed.upgrade()) else {
                    return glib::ControlFlow::Break;
                };
                let rate = [100, 500, 2_000, 10_000]
                    .get(speed.selected() as usize)
                    .copied()
                    .unwrap_or(500);
                let batch = clock.borrow_mut().advance(frame.frame_time(), rate);
                if batch > 0 {
                    slider.set_value((slider.value() + batch as f64).min(total as f64));
                }
                if playing.get() {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        });
    }
    let play = play.downgrade();
    let pause = move || {
        playing.set(false);
        if let Some(play) = play.upgrade() {
            play.set_icon_name("media-playback-start-symbolic");
        }
    };
    (panel, pause)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn playback_clock_is_refresh_rate_independent_and_bounds_catchup() {
        for frames in [25, 60, 120, 144] {
            let mut clock = PlaybackClock::default();
            let commands: usize = (0..=frames)
                .map(|frame| clock.advance(frame * 1_000_000 / frames, 500))
                .sum();
            assert_eq!(commands, 500);
        }
        let mut clock = PlaybackClock::default();
        assert_eq!(clock.advance(0, 10_000), 0);
        assert_eq!(clock.advance(5_000_000, 10_000), 1_000);
    }

    #[test]
    fn navigation_uses_actual_color_changes_not_unique_rgb() {
        let seq = [
            Step {
                x: 0,
                y: 0,
                color: 5,
                block: 0,
                command: Command::Stitch,
            },
            Step {
                x: 0,
                y: 0,
                color: 5,
                block: 1,
                command: Command::ColorChange,
            },
            Step {
                x: 1,
                y: 0,
                color: 5,
                block: 1,
                command: Command::Stitch,
            },
            Step {
                x: 1,
                y: 0,
                color: 7,
                block: 2,
                command: Command::ColorChange,
            },
            Step {
                x: 2,
                y: 0,
                color: 7,
                block: 2,
                command: Command::Jump,
            },
        ];
        let blocks = color_blocks(&seq);
        assert_eq!(
            blocks
                .iter()
                .map(|b| (b.start, b.stitches))
                .collect::<Vec<_>>(),
            [(0, 1), (2, 1), (4, 0)]
        );
        assert_eq!(active_block(&blocks, 1), 0);
        assert_eq!(active_block(&blocks, 2), 1);
        assert_eq!(active_block(&blocks, 5), 2);
    }
    #[test]
    fn progressive_raster_omits_unsewn_travel() {
        let view = View {
            scale: 1.,
            cx: 0.,
            cy: 0.,
            ox: 5.,
            oy: 10.,
            hoop: None,
        };
        let seq = [
            Step {
                x: 20,
                y: 0,
                color: 0x000000,
                block: 0,
                command: Command::Jump,
            },
            Step {
                x: 40,
                y: 0,
                color: 0x000000,
                block: 0,
                command: Command::Stitch,
            },
        ];
        let mut raster = Raster {
            surface: cairo::ImageSurface::create(cairo::Format::ARgb32, 64, 32).unwrap(),
            key: (64, 32, 0, false),
            rendered: 0,
            view,
            camera: Default::default(),
        };
        raster.advance(&seq, 1, view, false);
        assert_eq!(raster.rendered, 1);
        raster.advance(&seq, 2, view, false);
        assert_eq!(raster.rendered, 2);
        let stride = raster.surface.stride() as usize;
        let data = raster.surface.data().unwrap();
        let pixel = |x: usize, y: usize| {
            u32::from_ne_bytes(
                data[y * stride + x * 4..y * stride + x * 4 + 4]
                    .try_into()
                    .unwrap(),
            )
        };
        assert_eq!(pixel(15, 10), 0);
        assert_ne!(pixel(35, 10), 0);
    }
}
