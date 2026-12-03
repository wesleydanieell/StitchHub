use super::{Queue, Ui, result};
use adw::prelude::*;
use gtk::{gdk, glib};

#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "StitchHubQueueMove")]
struct QueueMove(Vec<i64>);

pub(super) fn attach(ui: &Ui, card: &gtk::Box, id: i64) {
    let drag = gtk::DragSource::builder()
        .actions(gdk::DragAction::MOVE)
        .build();
    let u = ui.clone();
    let weak = card.downgrade();
    drag.connect_prepare(move |_, x, y| {
        let card = weak.upgrade()?;
        // Do not take over the existing remove/retry/review controls.
        let mut picked = card.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(widget) = picked {
            if widget.is::<gtk::Button>() {
                return None;
            }
            if widget == card {
                break;
            }
            picked = widget.parent();
        }
        let state = u.state.borrow();
        if state.busy || !state.pending_ids.contains(&id) {
            return None;
        }
        drop(state);
        let selected = u.selected_jobs();
        let ids = if selected.contains(&id) {
            selected
        } else {
            vec![id]
        };
        if !ids
            .iter()
            .all(|id| u.state.borrow().pending_ids.contains(id))
        {
            u.report("Selecione apenas matrizes pendentes para reordenar.");
            return None;
        }
        Some(gdk::ContentProvider::for_value(&QueueMove(ids).to_value()))
    });
    let weak = card.downgrade();
    drag.connect_drag_begin(move |source, _| {
        if let Some(card) = weak.upgrade() {
            let paintable = gtk::WidgetPaintable::new(Some(&card));
            source.set_icon(Some(&paintable), card.width() / 2, card.height() / 2);
            card.add_css_class("queue-dragging");
        }
    });
    let weak = card.downgrade();
    drag.connect_drag_end(move |_, _, _| {
        if let Some(card) = weak.upgrade() {
            card.remove_css_class("queue-dragging");
        }
    });
    card.add_controller(drag);

    let target = gtk::DropTarget::new(QueueMove::static_type(), gdk::DragAction::MOVE);
    target.set_preload(true);
    for enter in [true, false] {
        let weak = card.downgrade();
        let u = ui.clone();
        let feedback = move |target: &gtk::DropTarget, x: f64, _: f64| {
            let Some(card) = weak.upgrade() else {
                return gdk::DragAction::empty();
            };
            clear_feedback(&card);
            if u.state.borrow().busy || !u.state.borrow().pending_ids.contains(&id) {
                return gdk::DragAction::empty();
            }
            if let Some(value) = target.value() {
                let Ok(payload) = value.get::<QueueMove>() else {
                    return gdk::DragAction::empty();
                };
                if payload.0.contains(&id)
                    || !payload
                        .0
                        .iter()
                        .all(|id| u.state.borrow().pending_ids.contains(id))
                {
                    return gdk::DragAction::empty();
                }
            }
            card.add_css_class(if x < f64::from(card.width()) / 2. {
                "queue-insert-before"
            } else {
                "queue-insert-after"
            });
            gdk::DragAction::MOVE
        };
        if enter {
            target.connect_enter(feedback);
        } else {
            target.connect_motion(feedback);
        }
    }
    let weak = card.downgrade();
    target.connect_leave(move |_| {
        if let Some(card) = weak.upgrade() {
            clear_feedback(&card);
        }
    });
    let weak = card.downgrade();
    let u = ui.clone();
    target.connect_drop(move |_, value, x, _| {
        let Some(card) = weak.upgrade() else {
            return false;
        };
        clear_feedback(&card);
        let Ok(payload) = value.get::<QueueMove>() else {
            return false;
        };
        if u.state.borrow().busy
            || payload.0.is_empty()
            || payload.0.contains(&id)
            || !u.state.borrow().pending_ids.contains(&id)
            || !payload
                .0
                .iter()
                .all(|id| u.state.borrow().pending_ids.contains(id))
        {
            return false;
        }
        let after = x >= f64::from(card.width()) / 2.;
        u.queue_action(move || {
            result(Queue::open().and_then(|mut q| q.reorder_relative(&payload.0, id, after)))
        });
        true
    });
    card.add_controller(target);
}
fn clear_feedback(card: &gtk::Box) {
    card.remove_css_class("queue-insert-before");
    card.remove_css_class("queue-insert-after");
}
