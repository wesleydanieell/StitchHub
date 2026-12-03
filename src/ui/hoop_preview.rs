use super::{Ui, clear, label, name, picture, result, work};
use crate::{
    hoops::{BP1530L, Fit},
    pec::Design,
};
use adw::prelude::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

#[derive(Clone)]
pub(super) struct Inspector {
    pub widget: gtk::Box,
    content: gtk::Box,
    generation: Rc<Cell<u64>>,
    current: Rc<RefCell<Option<PathBuf>>>,
}

impl Inspector {
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.add_css_class("inspector");
        widget.set_width_request(290);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        widget.append(&super::scroll(&content));
        let panel = Self {
            widget,
            content,
            generation: Rc::new(Cell::new(0)),
            current: Rc::new(RefCell::new(None)),
        };
        panel.message("Selecione uma matriz para visualizar suas propriedades.");
        panel
    }
    fn message(&self, message: &str) {
        clear(&self.content);
        self.content.append(&label("Visualizador", "title-4"));
        let hint = label(message, "dim-label");
        hint.set_wrap(true);
        self.content.append(&hint);
    }
    pub fn select(&self, paths: Vec<PathBuf>) {
        let path = if paths.len() == 1 {
            Some(paths[0].clone())
        } else {
            None
        };
        if path.is_some() && *self.current.borrow() == path {
            return;
        }
        *self.current.borrow_mut() = path.clone();
        let request_id = self.generation.get() + 1;
        self.generation.set(request_id);
        let Some(path) = path else {
            self.message(if paths.is_empty() {
                "Selecione uma matriz para visualizar suas propriedades."
            } else {
                "Selecione apenas uma matriz para visualizar seus detalhes."
            });
            return;
        };
        self.message("Carregando matriz…");
        if !crate::library::preview_supported(&path) {
            self.message("Este formato ainda não possui leitor de geometria.");
            return;
        }
        let title = name(&path);
        let panel = self.clone();
        work(
            move || {
                result((|| {
                    let d = Design::read(&path)?;
                    let (w, h) = d.checked_dimensions();
                    let previews = BP1530L.map(|hoop| {
                        let fit = hoop.fit(w, h);
                        (hoop, fit, d.hoop_svg(hoop, fit))
                    });
                    Ok((w, h, d.stitches, d.colors, d.svg(), previews))
                })())
            },
            move |out| {
                if panel.generation.get() != request_id {
                    return;
                }
                match out {
                    Ok((w, h, stitches, colors, svg, items)) => {
                        clear(&panel.content);
                        panel.content.append(&label("Visualizador", "title-4"));
                        let filename = label(&title, "heading");
                        filename.set_wrap(true);
                        panel.content.append(&filename);
                        panel.content.append(&picture(Some(&svg), 248));
                        panel.content.append(&label(
                            &format!("{:.1} × {:.1} mm", f64::from(w) / 10., f64::from(h) / 10.),
                            "heading",
                        ));
                        panel.content.append(&label(
                            &format!("{stitches} pontos · {colors} cores"),
                            "dim-label",
                        ));
                        panel
                            .content
                            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                        panel.content.append(&label("Bastidores", "heading"));
                        panel.content.append(&label("Brother BP1530L", "dim-label"));
                        for (hoop, fit, svg) in items {
                            let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
                            row.add_css_class("card");
                            row.append(&picture(Some(&svg), 84));
                            let info = gtk::Box::new(gtk::Orientation::Vertical, 5);
                            info.set_valign(gtk::Align::Center);
                            info.set_hexpand(true);
                            info.append(&label(
                                &format!("{} × {} mm", hoop.width / 10, hoop.height / 10),
                                "heading",
                            ));
                            let (text, symbol, class) = match fit {
                                Fit::Fits => ("Cabe", "emblem-ok-symbolic", "success"),
                                Fit::Rotated => {
                                    ("Cabe a 90°", "object-rotate-right-symbolic", "warning")
                                }
                                Fit::TooLarge => ("Não cabe", "dialog-error-symbolic", "error"),
                            };
                            let line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
                            let image = gtk::Image::from_icon_name(symbol);
                            image.add_css_class(class);
                            line.append(&image);
                            line.append(&label(text, class));
                            info.append(&line);
                            row.append(&info);
                            panel.content.append(&row);
                        }
                        let note = label(
                            "Área útil tracejada. Comparação centralizada; rotação apenas ilustrativa.",
                            "caption",
                        );
                        note.set_wrap(true);
                        panel.content.append(&note);
                    }
                    Err(e) => panel.message(&e),
                }
            },
        );
    }
}

impl Ui {
    pub(super) fn inspect_hoops(&self) {
        self.inspector_toggle.set_active(true);
        self.inspector.select(self.selected());
    }
}
