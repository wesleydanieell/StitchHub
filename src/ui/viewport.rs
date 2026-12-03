use adw::prelude::*;
use gtk::{gdk, glib};
use std::{cell::Cell, rc::Rc};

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
    fn bounded(mut self) -> Self {
        let limit = (self.zoom - 1.) / 2.;
        self.x = self.x.clamp(-limit, limit);
        self.y = self.y.clamp(-limit, limit);
        self
    }
}

#[derive(Clone)]
pub(super) struct Viewport {
    camera: Rc<Cell<Camera>>,
    area: gtk::DrawingArea,
    caption: gtk::Label,
}
impl Viewport {
    pub fn new() -> (Self, gtk::Box) {
        let area = gtk::DrawingArea::new();
        area.set_content_width(248);
        area.set_content_height(248);
        area.set_hexpand(true);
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
            caption,
        };
        for (button, factor) in [(&minus, 0.8), (&plus, 1.25), (&reset, 0.)] {
            let camera = viewport.camera.clone();
            let area = viewport.area.downgrade();
            let caption = viewport.caption.downgrade();
            button.connect_clicked(move |_| {
                camera.set(if factor == 0. {
                    Camera::default()
                } else {
                    camera.get().zoom_at(factor, 0., 0.)
                });
                refresh(&camera, &area, &caption);
            });
        }
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let camera = viewport.camera.clone();
        let area = viewport.area.downgrade();
        let caption = viewport.caption.downgrade();
        scroll.connect_scroll(move |controller, _, dy| {
            if !controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
            {
                return glib::Propagation::Proceed;
            }
            let Some(widget) = area.upgrade() else {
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
            camera.set(camera.get().zoom_at(1.2_f64.powf(-dy), ax, ay));
            refresh(&camera, &area, &caption);
            glib::Propagation::Stop
        });
        viewport.area.add_controller(scroll);
        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        let start = Rc::new(Cell::new(Camera::default()));
        {
            let start = start.clone();
            let camera = viewport.camera.clone();
            drag.connect_drag_begin(move |g, _, _| {
                let c = camera.get();
                start.set(c);
                if c.zoom <= 1. {
                    g.set_state(gtk::EventSequenceState::Denied);
                } else {
                    g.set_state(gtk::EventSequenceState::Claimed);
                }
            });
        }
        {
            let camera = viewport.camera.clone();
            let area = viewport.area.downgrade();
            let caption = viewport.caption.downgrade();
            drag.connect_drag_update(move |_, dx, dy| {
                let Some(widget) = area.upgrade() else {
                    return;
                };
                let c = start.get();
                camera.set(
                    Camera {
                        x: c.x + dx / f64::from(widget.width().max(1)),
                        y: c.y + dy / f64::from(widget.height().max(1)),
                        ..c
                    }
                    .bounded(),
                );
                refresh(&camera, &area, &caption);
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

pub(super) fn static_preview() -> (gtk::Box, impl Fn(&str)) {
    let (viewport, panel) = Viewport::new();
    let pixbuf = Rc::new(std::cell::RefCell::new(None::<gtk::gdk_pixbuf::Pixbuf>));
    let camera = viewport.state();
    {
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
    let area = viewport.area().downgrade();
    let update = move |svg: &str| {
        *pixbuf.borrow_mut() = None;
        if let Ok(loader) = gtk::gdk_pixbuf::PixbufLoader::with_type("svg") {
            loader.set_size(1024, 1024);
            if loader.write(svg.as_bytes()).is_ok() && loader.close().is_ok() {
                *pixbuf.borrow_mut() = loader.pixbuf();
            }
        }
        if let Some(area) = area.upgrade() {
            area.queue_draw();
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
