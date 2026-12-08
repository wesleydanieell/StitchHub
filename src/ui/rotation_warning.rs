use super::{label, queue::RotationWarning};
use adw::prelude::*;
use gtk::gdk;

fn orientation(warning: &RotationWarning, rotated: bool) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.set_hexpand(true);
    let area = gtk::DrawingArea::new();
    area.set_content_width(100);
    area.set_content_height(104);
    let (width, height) = if rotated {
        (warning.height, warning.width)
    } else {
        (warning.width, warning.height)
    };
    let hoop = warning.area;
    area.set_draw_func(move |widget, cr, w, h| {
        let longest = f64::from(hoop.width.max(hoop.height).max(width).max(height));
        let scale = (f64::from(w.min(h)) - 12.).max(1.) / longest;
        let centered_rect = |width: u32, height: u32| {
            let (rw, rh) = (f64::from(width) * scale, f64::from(height) * scale);
            cr.rectangle((f64::from(w) - rw) / 2., (f64::from(h) - rh) / 2., rw, rh);
        };
        #[allow(deprecated)]
        let color = |name, fallback| {
            widget
                .style_context()
                .lookup_color(name)
                .unwrap_or(fallback)
        };
        let outline = color("window_fg_color", gdk::RGBA::new(0.5, 0.5, 0.5, 1.));
        let design = if rotated {
            color("success_color", gdk::RGBA::new(0.18, 0.65, 0.36, 1.))
        } else {
            color("warning_color", gdk::RGBA::new(0.87, 0.55, 0.12, 1.))
        };
        let source = |c: gdk::RGBA, alpha| {
            cr.set_source_rgba(
                f64::from(c.red()),
                f64::from(c.green()),
                f64::from(c.blue()),
                alpha,
            );
        };
        centered_rect(hoop.width, hoop.height);
        source(outline, 0.65);
        cr.set_line_width(1.5);
        cr.set_dash(&[4., 3.], 0.);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.);
        centered_rect(width, height);
        source(design, 0.25);
        let _ = cr.fill_preserve();
        source(design, 1.);
        cr.set_line_width(2.);
        let _ = cr.stroke();
    });
    column.append(&area);
    let status = label(
        if rotated { "Após girar" } else { "Original" },
        if rotated { "success" } else { "warning" },
    );
    status.set_xalign(0.5);
    column.append(&status);
    let dimensions = label(&crate::hoops::Hoop { width, height }.name(), "caption");
    dimensions.set_xalign(0.5);
    column.append(&dimensions);
    column
}

pub(super) fn dialog(warnings: &[RotationWarning], title: &str) -> adw::AlertDialog {
    let first = &warnings[0];
    let body = if warnings.len() == 1 {
        "Gire 90° na máquina antes de bordar. O arquivo não será alterado."
    } else {
        "Gire as matrizes indicadas na máquina. Os arquivos não serão alterados."
    };
    let dialog = adw::AlertDialog::new(Some(title), Some(body));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let filename = label(&first.name, "heading");
    filename.set_xalign(0.5);
    filename.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    filename.set_tooltip_text(Some(&first.name));
    content.append(&filename);
    let visual = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    visual.append(&orientation(first, false));
    let arrow = gtk::Box::new(gtk::Orientation::Vertical, 4);
    arrow.set_valign(gtk::Align::Center);
    let icon = gtk::Image::from_icon_name("object-rotate-right-symbolic");
    icon.set_pixel_size(24);
    arrow.append(&icon);
    let angle = label("90°", "caption");
    angle.set_xalign(0.5);
    arrow.append(&angle);
    visual.append(&arrow);
    visual.append(&orientation(first, true));
    content.append(&visual);
    let area = label(
        &format!("Área da máquina: {}", first.area.name()),
        "dim-label",
    );
    area.set_xalign(0.5);
    content.append(&area);
    if warnings.len() > 1 {
        let more = label(
            &format!("Mais {} matriz(es)", warnings.len() - 1),
            "heading",
        );
        content.append(&more);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for warning in warnings.iter().skip(1).take(6) {
            let name = label(&warning.name, "caption");
            name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            name.set_tooltip_text(Some(&warning.name));
            list.append(&name);
        }
        if warnings.len() > 7 {
            list.append(&label(
                &format!("… e mais {}", warnings.len() - 7),
                "dim-label",
            ));
        }
        let scroll = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(84)
            .build();
        content.append(&scroll);
    }
    dialog.set_extra_child(Some(&content));
    dialog
}
