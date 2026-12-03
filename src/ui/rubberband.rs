use adw::prelude::*;
use gtk::{gdk, glib, graphene};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};

#[derive(Clone, Copy, Debug)]
struct Rect {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Rect {
    fn between(a: (f64, f64), b: (f64, f64)) -> Self {
        Self {
            left: a.0.min(b.0),
            top: a.1.min(b.1),
            right: a.0.max(b.0),
            bottom: a.1.max(b.1),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Replace,
    Add,
    Toggle,
}

impl Mode {
    fn selected(self, previous: bool, inside: bool) -> bool {
        match self {
            Self::Replace => inside,
            Self::Add => previous || inside,
            Self::Toggle => previous ^ inside,
        }
    }
}

struct Drag {
    anchor: (f64, f64),
    pointer: (f64, f64),
    scroll_start: f64,
    initial: HashSet<i32>,
    mode: Mode,
    moved: bool,
}

impl Drag {
    fn rectangle(&self, scroll: f64) -> Rect {
        Rect::between(
            (self.anchor.0, self.anchor.1 + self.scroll_start - scroll),
            self.pointer,
        )
    }
}

fn apply(grid: &gtk::FlowBox, overlay: &gtk::Overlay, drag: &Drag, scroll: f64) {
    let area = drag.rectangle(scroll);
    let mut index = 0;
    while let Some(child) = grid.child_at_index(index) {
        if let Some(bounds) = child.compute_bounds(overlay) {
            let rect = Rect {
                left: f64::from(bounds.x()),
                top: f64::from(bounds.y()),
                right: f64::from(bounds.x() + bounds.width()),
                bottom: f64::from(bounds.y() + bounds.height()),
            };
            let desired = drag
                .mode
                .selected(drag.initial.contains(&index), area.overlaps(rect));
            if desired != child.is_selected() {
                if desired {
                    grid.select_child(&child);
                } else {
                    grid.unselect_child(&child);
                }
            }
        }
        index += 1;
    }
}

// Only empty-space drags begin rubber-band selection. Card drags and
// clicks retain their native behavior.
pub(super) fn wrap(grid: &gtk::FlowBox, scroll: &gtk::ScrolledWindow) -> gtk::Overlay {
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(scroll));
    let canvas = gtk::DrawingArea::new();
    canvas.set_can_target(false);
    canvas.set_focusable(false);
    canvas.set_hexpand(true);
    canvas.set_vexpand(true);
    overlay.add_overlay(&canvas);
    let drag = Rc::new(RefCell::new(None::<Drag>));
    let adjustment = scroll.vadjustment();
    let ticking = Rc::new(Cell::new(false));
    {
        let drag = drag.clone();
        let adjustment = adjustment.clone();
        canvas.set_draw_func(move |widget, cr, _, _| {
            let state = drag.borrow();
            let Some(d) = state.as_ref().filter(|d| d.moved) else {
                return;
            };
            let r = d.rectangle(adjustment.value());
            #[allow(deprecated)]
            let color = widget
                .style_context()
                .lookup_color("accent_bg_color")
                .unwrap_or(gdk::RGBA::new(0.21, 0.52, 0.89, 1.));
            let (red, green, blue) = (
                f64::from(color.red()),
                f64::from(color.green()),
                f64::from(color.blue()),
            );
            cr.rectangle(r.left, r.top, r.right - r.left, r.bottom - r.top);
            cr.set_source_rgba(red, green, blue, 0.16);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(red, green, blue, 0.95);
            cr.set_line_width(1.);
            let _ = cr.stroke();
        });
    }
    let gesture = gtk::GestureDrag::new();
    gesture.set_button(1);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let drag = drag.clone();
        let grid = grid.clone();
        let overlay = overlay.downgrade();
        let scroll = scroll.clone();
        let adjustment = adjustment.clone();
        let ticking = ticking.clone();
        let canvas = canvas.clone();
        gesture.connect_drag_begin(move |g, x, y| {
            let Some(overlay) = overlay.upgrade() else {
                return;
            };
            let point = graphene::Point::new(x as f32, y as f32);
            // Exclude scrollbars and existing file cards.
            let viewport = scroll.child();
            let inside = viewport
                .as_ref()
                .and_then(|v| {
                    v.compute_point(&overlay, &graphene::Point::new(0., 0.))
                        .map(|p| (v, p))
                })
                .is_some_and(|(v, p)| {
                    x >= f64::from(p.x())
                        && x < f64::from(p.x() + v.width() as f32)
                        && y >= f64::from(p.y())
                        && y < f64::from(p.y() + v.height() as f32)
                });
            let on_card = overlay
                .compute_point(&grid, &point)
                .is_some_and(|p| grid.child_at_pos(p.x() as i32, p.y() as i32).is_some());
            if !inside || on_card {
                g.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            let mods = g.current_event_state();
            let mode = if mods.contains(gdk::ModifierType::CONTROL_MASK) {
                Mode::Toggle
            } else if mods.contains(gdk::ModifierType::SHIFT_MASK) {
                Mode::Add
            } else {
                Mode::Replace
            };
            let initial = grid.selected_children().iter().map(|c| c.index()).collect();
            *drag.borrow_mut() = Some(Drag {
                anchor: (x, y),
                pointer: (x, y),
                scroll_start: adjustment.value(),
                initial,
                mode,
                moved: false,
            });
            g.set_state(gtk::EventSequenceState::Claimed);
            // Request frame callbacks only while a selection gesture is active.
            if !ticking.replace(true) {
                let ticking = ticking.clone();
                let drag = drag.clone();
                let grid = grid.clone();
                let adjustment = adjustment.clone();
                let canvas = canvas.clone();
                overlay.add_tick_callback(move |overlay, _| {
                    let state = drag.borrow();
                    let Some(d) = state.as_ref() else {
                        ticking.set(false);
                        return glib::ControlFlow::Break;
                    };
                    if d.moved {
                        let h = f64::from(overlay.height());
                        let speed = if d.pointer.1 < 24. {
                            -((24. - d.pointer.1) / 4.).min(24.)
                        } else if d.pointer.1 > h - 24. {
                            ((d.pointer.1 - h + 24.) / 4.).min(24.)
                        } else {
                            0.
                        };
                        let before = adjustment.value();
                        let after = (before + speed).clamp(
                            adjustment.lower(),
                            (adjustment.upper() - adjustment.page_size()).max(adjustment.lower()),
                        );
                        if (after - before).abs() > 0.1 {
                            adjustment.set_value(after);
                            apply(&grid, overlay, d, after);
                            canvas.queue_draw();
                        }
                    }
                    glib::ControlFlow::Continue
                });
            }
        });
    }
    {
        let drag = drag.clone();
        let grid = grid.clone();
        let overlay = overlay.downgrade();
        let adjustment = adjustment.clone();
        let canvas = canvas.clone();
        gesture.connect_drag_update(move |_, dx, dy| {
            let Some(overlay) = overlay.upgrade() else {
                return;
            };
            let mut state = drag.borrow_mut();
            let Some(d) = state.as_mut() else {
                return;
            };
            d.pointer = (d.anchor.0 + dx, d.anchor.1 + dy);
            d.moved |= dx.abs().max(dy.abs()) >= 4.;
            if d.moved {
                apply(&grid, &overlay, d, adjustment.value());
                canvas.queue_draw();
            }
        });
    }
    {
        let drag = drag.clone();
        let grid = grid.clone();
        let canvas = canvas.clone();
        gesture.connect_drag_end(move |_, _, _| {
            if let Some(d) = drag.borrow_mut().take()
                && !d.moved
                && matches!(d.mode, Mode::Replace)
            {
                grid.unselect_all();
            }
            canvas.queue_draw();
        });
    }
    {
        let drag = drag.clone();
        let canvas = canvas.clone();
        gesture.connect_cancel(move |_, _| {
            drag.borrow_mut().take();
            canvas.queue_draw();
        });
    }
    overlay.add_controller(gesture);
    overlay
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rectangle_accepts_reverse_drag_and_excludes_touching_edges() {
        let area = Rect::between((90., 90.), (10., 10.));
        assert!(area.overlaps(Rect::between((0., 0.), (20., 20.))));
        assert!(!area.overlaps(Rect::between((90., 20.), (100., 40.))));
    }
    #[test]
    fn modifier_modes_preserve_or_toggle_prior_selection() {
        assert!(!Mode::Replace.selected(true, false));
        assert!(Mode::Add.selected(true, false));
        assert!(Mode::Add.selected(false, true));
        assert!(!Mode::Toggle.selected(true, true));
        assert!(Mode::Toggle.selected(true, false));
    }
    #[test]
    fn scroll_does_not_move_content_anchor() {
        let d = Drag {
            anchor: (10., 30.),
            pointer: (80., 90.),
            scroll_start: 20.,
            initial: HashSet::new(),
            mode: Mode::Replace,
            moved: true,
        };
        assert_eq!(d.rectangle(50.).top, 0.);
        assert_eq!(d.rectangle(50.).bottom, 90.);
    }
}
