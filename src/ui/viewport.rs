use adw::prelude::*;
use gtk::{gdk, glib};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Camera {
    pub zoom: f64,
    pub x: f64,
    pub y: f64,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.,
            x: 0.,
            y: 0.,
        }
    }
}
impl Camera {
    fn zoom_at(self, factor: f64, ax: f64, ay: f64) -> Self {
        let zoom = (self.zoom * factor).clamp(1., 8.);
        let ratio = zoom / self.zoom;
        Self {
            zoom,
            x: ax - (ax - self.x) * ratio,
            y: ay - (ay - self.y) * ratio,
        }
        .bounded()
    }
    fn interpolate(self, target: Self, t: f64) -> Self {
        let t = t.clamp(0., 1.);
        let mix = |a, b| a + (b - a) * t;
        Self {
            zoom: mix(self.zoom, target.zoom),
            x: mix(self.x, target.x),
            y: mix(self.y, target.y),
        }
        .bounded()
    }
    fn bounded(mut self) -> Self {
        let limit = (self.zoom - 1.) / 2.;
        self.x = self.x.clamp(-limit, limit);
        self.y = self.y.clamp(-limit, limit);
        self
    }
}

// The requested camera accumulates input independently of the rendered
// camera. Retargeting starts at the current frame; panning interrupts it.
struct CameraMotion {
    camera: Rc<Cell<Camera>>,
    target: Cell<Camera>,
    animation: RefCell<Option<adw::TimedAnimation>>,
    area: glib::WeakRef<gtk::DrawingArea>,
    caption: glib::WeakRef<gtk::Label>,
    animated: bool,
}

impl CameraMotion {
    fn interrupt(&self) {
        if let Some(animation) = self.animation.borrow_mut().take()
            && animation.state() == adw::AnimationState::Playing
        {
            animation.pause();
        }
        self.target.set(self.camera.get());
    }

    fn set_immediate(&self, camera: Camera) {
        self.interrupt();
        self.target.set(camera);
        self.camera.set(camera);
        refresh(&self.camera, &self.area, &self.caption);
    }

    fn zoom(&self, factor: f64, ax: f64, ay: f64) {
        let target = if factor == 0. {
            Camera::default()
        } else {
            self.target.get().zoom_at(factor, ax, ay)
        };
        self.interrupt();
        let from = self.camera.get();
        let Some(area) = self.area.upgrade() else {
            return;
        };
        if !self.animated || from == target {
            self.set_immediate(target);
            return;
        }
        self.target.set(target);
        let (camera, weak, caption) =
            (self.camera.clone(), self.area.clone(), self.caption.clone());
        let update = adw::CallbackAnimationTarget::new(move |t| {
            camera.set(from.interpolate(target, t));
            refresh(&camera, &weak, &caption);
        });
        let animation = adw::TimedAnimation::new(&area, 0., 1., 120, update);
        animation.set_easing(adw::Easing::EaseOutCubic);
        animation.play();
        *self.animation.borrow_mut() = Some(animation);
    }
}

#[derive(Clone)]
pub(super) struct Viewport {
    camera: Rc<Cell<Camera>>,
    area: gtk::DrawingArea,
}
impl Viewport {
    pub fn new(animated_zoom: bool) -> (Self, gtk::Box) {
        let area = gtk::DrawingArea::new();
        area.set_content_width(248);
        area.set_content_height(248);
        area.set_hexpand(true);
        // Use the available width when the inspector is resized, without
        // letting a very wide panel consume an unbounded vertical area.
        area.connect_resize(|area, width, _| {
            let height = width.clamp(248, 560);
            if area.content_height() != height {
                area.set_content_height(height);
            }
        });
        area.add_css_class("card");
        area.set_tooltip_text(Some("Ctrl + rolagem: zoom · Arraste para navegar"));
        let caption = super::label("100%", "caption");
        caption.set_xalign(0.5);
        caption.set_hexpand(true);
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 4);
        panel.append(&area);
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let minus = super::icon("zoom-out-symbolic", "Diminuir zoom");
        let plus = super::icon("zoom-in-symbolic", "Aumentar zoom");
        let reset = super::icon("zoom-fit-best-symbolic", "Ajustar visualização");
        for button in [&minus, &plus, &reset] {
            button.add_css_class("flat");
        }
        controls.append(&minus);
        controls.append(&caption);
        controls.append(&plus);
        controls.append(&reset);
        panel.append(&controls);
        let viewport = Self {
            camera: Rc::new(Cell::new(Camera::default())),
            area,
        };
        let motion = Rc::new(CameraMotion {
            camera: viewport.camera.clone(),
            target: Cell::new(Camera::default()),
            animation: RefCell::new(None),
            area: viewport.area.downgrade(),
            caption: caption.downgrade(),
            animated: animated_zoom,
        });
        for (button, factor) in [(&minus, 0.8), (&plus, 1.25), (&reset, 0.)] {
            let motion = motion.clone();
            button.connect_clicked(move |_| motion.zoom(factor, 0., 0.));
        }
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let scroll_motion = motion.clone();
        scroll.connect_scroll(move |controller, _, dy| {
            if !controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            let Some(widget) = scroll_motion.area.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let (ax, ay) = controller
                .current_event()
                .and_then(|e| e.position())
                .and_then(|(x, y)| {
                    let root = widget.root()?.downcast::<gtk::Window>().ok()?;
                    let p = root
                        .compute_point(&widget, &gtk::graphene::Point::new(x as f32, y as f32))?;
                    Some((
                        f64::from(p.x()) / f64::from(widget.width().max(1)) - 0.5,
                        f64::from(p.y()) / f64::from(widget.height().max(1)) - 0.5,
                    ))
                })
                .unwrap_or((0., 0.));
            scroll_motion.zoom(1.2_f64.powf(-dy), ax, ay);
            glib::Propagation::Stop
        });
        viewport.area.add_controller(scroll);
        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        let start = Rc::new(Cell::new(Camera::default()));
        {
            let start = start.clone();
            let motion = motion.clone();
            drag.connect_drag_begin(move |g, _, _| {
                motion.interrupt();
                let c = motion.camera.get();
                start.set(c);
                if c.zoom <= 1. {
                    g.set_state(gtk::EventSequenceState::Denied);
                } else {
                    g.set_state(gtk::EventSequenceState::Claimed);
                }
            });
        }
        {
            let motion = motion.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                let Some(widget) = motion.area.upgrade() else {
                    return;
                };
                let c = start.get();
                motion.set_immediate(
                    Camera {
                        x: c.x + dx / f64::from(widget.width().max(1)),
                        y: c.y + dy / f64::from(widget.height().max(1)),
                        ..c
                    }
                    .bounded(),
                );
            });
        }
        viewport.area.add_controller(drag);
        (viewport, panel)
    }
    pub fn area(&self) -> &gtk::DrawingArea {
        &self.area
    }
    pub fn state(&self) -> Rc<Cell<Camera>> {
        self.camera.clone()
    }
}

type PreviewImage = Rc<std::cell::RefCell<Option<gtk::gdk_pixbuf::Pixbuf>>>;

fn attach_preview(viewport: &Viewport, pixbuf: &PreviewImage) {
    let camera = viewport.state();
    let pixbuf = pixbuf.clone();
    viewport.area().set_draw_func(move |_, cr, w, h| {
        let borrowed = pixbuf.borrow();
        let Some(p) = borrowed.as_ref() else {
            return;
        };
        let c = camera.get();
        let size = f64::from(w.min(h)) * c.zoom;
        let x = (f64::from(w) - size) / 2. + c.x * f64::from(w);
        let y = (f64::from(h) - size) / 2. + c.y * f64::from(h);
        let _ = cr.save();
        cr.translate(x, y);
        cr.scale(size / f64::from(p.width()), size / f64::from(p.height()));
        cr.set_source_pixbuf(p, 0., 0.);
        let _ = cr.paint();
        let _ = cr.restore();
    });
}

pub(super) fn static_preview() -> (gtk::Box, impl Fn(Option<super::thumbnails::Pixels>)) {
    let (viewport, panel) = Viewport::new(true);
    let pixbuf: PreviewImage = Rc::new(std::cell::RefCell::new(None));
    attach_preview(&viewport, &pixbuf);
    let expand = super::icon("view-fullscreen-symbolic", "Ampliar visualização");
    expand.add_css_class("flat");
    expand.set_sensitive(false);
    if let Some(controls) = panel.last_child().and_downcast::<gtk::Box>() {
        controls.append(&expand);
    }
    let image = pixbuf.clone();
    expand.connect_clicked(move |button| {
        let Some(parent) = button.root().and_downcast::<gtk::Window>() else {
            return;
        };
        // Freeze the current image in the dialog. No re-read, re-decode or
        // mutation of the design, and no hidden dependency on selection.
        let Some(pixels) = image.borrow().clone() else {
            return;
        };
        let snapshot = Rc::new(std::cell::RefCell::new(Some(pixels)));
        let (large, content) = Viewport::new(true);
        large.area().set_vexpand(true);
        attach_preview(&large, &snapshot);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&adw::HeaderBar::new());
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.set_vexpand(true);
        root.append(&content);
        let window = adw::Window::builder()
            .title("Prévia da matriz")
            .transient_for(&parent)
            .modal(true)
            .default_width(820)
            .default_height(760)
            .build();
        window.set_content(Some(&root));
        window.present();
    });
    let area = viewport.area().downgrade();
    let expand = expand.downgrade();
    let fade = std::cell::RefCell::new(None::<adw::TimedAnimation>);
    let update = move |pixels: Option<super::thumbnails::Pixels>| {
        if let Some(previous) = fade.borrow_mut().take() {
            previous.skip();
        }
        *pixbuf.borrow_mut() = pixels.map(super::thumbnails::Pixels::pixbuf);
        if let Some(button) = expand.upgrade() {
            button.set_sensitive(pixbuf.borrow().is_some());
        }
        if let Some(area) = area.upgrade() {
            area.queue_draw();
            if pixbuf.borrow().is_some() {
                *fade.borrow_mut() = Some(super::fade_in(&area));
            }
        }
    };
    (panel, update)
}

fn refresh(
    camera: &Cell<Camera>,
    area: &glib::WeakRef<gtk::DrawingArea>,
    caption: &glib::WeakRef<gtk::Label>,
) {
    let c = camera.get();
    if let Some(area) = area.upgrade() {
        area.set_cursor_from_name(Some(if c.zoom > 1. { "grab" } else { "default" }));
        area.queue_draw();
    }
    if let Some(caption) = caption.upgrade() {
        caption.set_text(&format!("{:.0}%", c.zoom * 100.));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpolated_zoom_stays_bounded_and_preserves_anchor() {
        let start = Camera::default();
        let target = start.zoom_at(4., 0.25, -0.25);
        assert_eq!(start.interpolate(target, 0.), start);
        assert_eq!(start.interpolate(target, 1.), target);
        let mid = start.interpolate(target, 0.5);
        assert_eq!(mid.zoom, 2.5);
        assert_eq!(mid.x, -0.375);
        assert_eq!(mid.y, 0.375);
        assert_eq!(mid.bounded(), mid);
        assert_eq!(target.interpolate(start, 1.), start);
    }

    #[test]
    fn zoom_anchor_and_pan_bounds() {
        let c = Camera::default().zoom_at(2., 0.25, -0.25);
        assert_eq!(
            c,
            Camera {
                zoom: 2.,
                x: -0.25,
                y: 0.25
            }
        );
        assert_eq!(c.zoom_at(0.1, 0., 0.), Camera::default());
        let c = Camera {
            zoom: 2.,
            x: 10.,
            y: -10.,
        }
        .bounded();
        assert_eq!((c.x, c.y), (0.5, -0.5));
        assert_eq!(c.zoom_at(100., 0., 0.).zoom, 8.);
    }
}
