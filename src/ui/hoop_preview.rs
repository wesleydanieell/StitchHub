use super::{Ui, clear, label, name, picture, result, work};
use crate::{
    hoops::{BP1530L, Fit, Hoop},
    pec::Design,
};
use adw::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    rc::Rc,
};

#[derive(Clone, PartialEq, Eq)]
struct SelectionItem {
    path: PathBuf,
    metadata: Option<(u16, u16, usize, usize)>,
    invalid: bool,
}

impl SelectionItem {
    fn format(&self) -> String {
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("?")
            .to_uppercase()
    }
}

fn retained_index(previous: &[SelectionItem], active: usize, next: &[SelectionItem]) -> usize {
    previous
        .get(active)
        .and_then(|item| {
            next.iter()
                .position(|candidate| candidate.path == item.path)
        })
        .unwrap_or_else(|| active.min(next.len().saturating_sub(1)))
}

struct Preview {
    hoop: Hoop,
    fit: Fit,
    svg: String,
}

fn hoop_name(hoop: Hoop) -> String {
    format!("{} × {} mm", hoop.width / 10, hoop.height / 10)
}

fn fit_status(fit: Fit) -> (&'static str, &'static str, &'static str) {
    match fit {
        Fit::Fits => ("Cabe", "emblem-ok-symbolic", "success"),
        Fit::Rotated => (
            "Cabe se girado 90°",
            "object-rotate-right-symbolic",
            "warning",
        ),
        Fit::TooLarge => ("Não cabe", "dialog-error-symbolic", "error"),
    }
}

fn dimensions(w: u32, h: u32) -> String {
    format!("{:.1} × {:.1} mm", f64::from(w) / 10., f64::from(h) / 10.)
}

fn set_status(image: &gtk::Image, status: &gtk::Label, fit: Option<Fit>) {
    for class in ["dim-label", "success", "warning", "error"] {
        image.remove_css_class(class);
        status.remove_css_class(class);
    }
    if let Some(fit) = fit {
        let (text, symbol, class) = fit_status(fit);
        image.set_icon_name(Some(symbol));
        image.set_visible(true);
        status.set_text(text);
        status.set_tooltip_text(Some("Contorno destacado: limite da área útil do bastidor."));
        image.add_css_class(class);
        status.add_css_class(class);
    } else {
        image.set_visible(false);
        status.set_text("Visualização livre");
        status.set_tooltip_text(None);
        status.add_css_class("dim-label");
    }
}

fn comparison_row(item: &Preview) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("card");
    row.append(&picture(Some(&item.svg), 84));
    let info = gtk::Box::new(gtk::Orientation::Vertical, 5);
    info.set_valign(gtk::Align::Center);
    info.set_hexpand(true);
    info.append(&label(&hoop_name(item.hoop), "heading"));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
    let image = gtk::Image::new();
    let status = label("", "");
    status.set_wrap(true);
    set_status(&image, &status, Some(item.fit));
    line.append(&image);
    line.append(&status);
    info.append(&line);
    row.append(&info);
    row
}

#[derive(Clone)]
pub(super) struct Inspector {
    pub widget: gtk::Box,
    content: gtk::Box,
    state: Rc<PreviewState>,
}

struct PreviewState {
    generation: Cell<u64>,
    current: RefCell<Vec<SelectionItem>>,
    active: Cell<usize>,
    preset: Rc<Cell<u32>>,
    compare: Rc<Cell<bool>>,
    expander: RefCell<Option<gtk::Expander>>,
}

impl Inspector {
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.add_css_class("inspector");
        widget.set_width_request(290);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
        content.set_margin_top(12);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        widget.append(&super::scroll(&content));
        let panel = Self {
            widget,
            content,
            state: Rc::new(PreviewState {
                generation: Cell::new(0),
                current: RefCell::new(vec![]),
                active: Cell::new(0),
                preset: Rc::new(Cell::new(0)),
                compare: Rc::new(Cell::new(false)),
                expander: RefCell::new(None),
            }),
        };
        panel.message("Selecione uma matriz para visualizar suas propriedades.");
        panel
    }

    fn reset(&self) {
        self.state.expander.borrow_mut().take();
        clear(&self.content);
        self.content.append(&label("Visualizador", "title-4"));
    }

    fn message(&self, message: &str) {
        self.reset();
        let hint = label(message, "dim-label");
        hint.set_wrap(true);
        self.content.append(&hint);
    }

    pub fn open_comparison(&self) {
        self.state.compare.set(true);
        if let Some(expander) = self.state.expander.borrow().as_ref() {
            expander.set_expanded(true);
        }
    }

    fn select(&self, items: Vec<SelectionItem>, enabled: bool) {
        self.widget.set_visible(enabled);
        let items = if enabled { items } else { vec![] };
        if *self.state.current.borrow() == items {
            return;
        }
        let previous = self.state.current.borrow();
        let active = retained_index(&previous, self.state.active.get(), &items);
        drop(previous);
        *self.state.current.borrow_mut() = items.clone();
        self.state.active.set(active);
        self.state.generation.set(self.state.generation.get() + 1);
        self.reset();
        if items.is_empty() {
            self.message("Selecione uma matriz para visualizar suas propriedades.");
            return;
        }

        let preview = gtk::Box::new(gtk::Orientation::Vertical, 10);
        if items.len() > 1 {
            let navigation = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let previous = super::icon("go-previous-symbolic", "Matriz anterior");
            let next = super::icon("go-next-symbolic", "Próxima matriz");
            previous.add_css_class("flat");
            next.add_css_class("flat");
            let counter = label("", "dim-label");
            counter.set_hexpand(true);
            counter.set_xalign(0.5);
            navigation.append(&previous);
            navigation.append(&counter);
            navigation.append(&next);
            self.content.append(&navigation);

            let update = {
                let panel = self.state.clone();
                let preview = preview.downgrade();
                // Button handlers hold weak references to their siblings.
                let counter = counter.downgrade();
                let previous = previous.downgrade();
                let next = next.downgrade();
                move |index: usize| {
                    let count = panel.current.borrow().len();
                    if index >= count {
                        return;
                    }
                    panel.active.set(index);
                    if let Some(counter) = counter.upgrade() {
                        counter.set_text(&format!("{} de {} matrizes", index + 1, count));
                    }
                    if let Some(previous) = previous.upgrade() {
                        previous.set_sensitive(index > 0);
                    }
                    if let Some(next) = next.upgrade() {
                        next.set_sensitive(index + 1 < count);
                    }
                    if let Some(preview) = preview.upgrade() {
                        panel.show_active(&preview);
                    }
                }
            };
            update(active);
            let update = Rc::new(update);
            {
                let update = update.clone();
                let state = self.state.clone();
                previous.connect_clicked(move |_| update(state.active.get().saturating_sub(1)));
            }
            {
                let state = self.state.clone();
                next.connect_clicked(move |_| update(state.active.get().saturating_add(1)));
            }
        } else {
            self.state.show_active(&preview);
        }
        self.content.append(&preview);
        if items.len() > 1 {
            self.content
                .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            self.summary(&items);
        }
    }

    fn summary(&self, items: &[SelectionItem]) {
        self.content.append(&label(
            &format!("{} matrizes selecionadas", items.len()),
            "heading",
        ));
        let mut formats = BTreeMap::<String, usize>::new();
        let mut known = 0;
        let mut stitches = 0usize;
        let mut colors = 0usize;
        for item in items {
            *formats.entry(item.format()).or_default() += 1;
            if let Some((_, _, s, c)) = item.metadata {
                known += 1;
                stitches = stitches.saturating_add(s);
                colors = colors.saturating_add(c);
            }
        }
        let types = formats
            .into_iter()
            .map(|(f, n)| format!("{n} {f}"))
            .collect::<Vec<_>>()
            .join(" · ");
        let types = label(&types, "dim-label");
        types.set_wrap(true);
        self.content.append(&types);
        if known > 0 {
            self.content
                .append(&label(&format!("{stitches} pontos no total"), "heading"));
            self.content.append(&label(
                &format!("{colors} blocos de cor no total"),
                "dim-label",
            ));
        }
        if known < items.len() {
            let hint = label(
                &format!(
                    "Metadados disponíveis para {known} de {} matrizes.",
                    items.len()
                ),
                "dim-label",
            );
            hint.set_wrap(true);
            self.content.append(&hint);
        }
        self.content
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        self.content.append(&label("Documentos", "heading"));
        for item in items {
            let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
            row.add_css_class("card");
            let title = label(&name(&item.path), "heading");
            title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            title.set_tooltip_text(Some(&item.path.to_string_lossy()));
            row.append(&title);
            let detail = match item.metadata {
                Some((w, h, s, c)) => {
                    format!("{}\n{s} pontos · {c} cores", dimensions(w.into(), h.into()))
                }
                None if item.invalid => "Arquivo inválido".into(),
                None => "Metadados indisponíveis".into(),
            };
            let detail = label(&detail, "dim-label");
            detail.set_wrap(true);
            row.append(&detail);
            self.content.append(&row);
        }
    }
}

impl PreviewState {
    fn show_active(self: &Rc<Self>, preview: &gtk::Box) {
        let request_id = self.generation.get() + 1;
        self.generation.set(request_id);
        self.expander.borrow_mut().take();
        clear(preview);
        let Some(item) = self.current.borrow().get(self.active.get()).cloned() else {
            return;
        };
        let filename = label(&name(&item.path), "heading");
        filename.set_wrap(true);
        preview.append(&filename);
        if item.invalid || item.metadata.is_none() {
            let hint = label(
                if item.invalid {
                    "Arquivo inválido."
                } else {
                    "Este formato ainda não possui leitor de geometria."
                },
                "dim-label",
            );
            hint.set_wrap(true);
            preview.append(&hint);
            return;
        }
        let path = item.path.clone();
        let panel = self.clone();
        let preview = preview.clone();
        let loading = label("Carregando matriz…", "dim-label");
        preview.append(&loading);
        work(
            move || {
                result((|| {
                    let d = Design::read(&path)?;
                    let (w, h) = d.checked_dimensions();
                    let previews = BP1530L.map(|hoop| {
                        let fit = hoop.fit(w, h);
                        Preview {
                            hoop,
                            fit,
                            svg: d.hoop_svg(hoop, fit),
                        }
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
                        preview.remove(&loading);
                        preview.append(&label("Bastidor · BP1530L", "dim-label"));
                        let names = std::iter::once("Sem bastidor".to_owned())
                            .chain(BP1530L.into_iter().map(hoop_name))
                            .collect::<Vec<_>>();
                        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
                        let picker = gtk::DropDown::from_strings(&refs);
                        picker.set_hexpand(true);
                        preview.append(&picker);

                        let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        preview.append(&main);
                        let line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
                        let image = gtk::Image::new();
                        let status = label("", "");
                        status.set_wrap(true);
                        line.append(&image);
                        line.append(&status);
                        preview.append(&line);
                        let items = Rc::new(items);
                        let update = {
                            let items = items.clone();
                            let chosen = panel.preset.clone();
                            move |index: u32| {
                                chosen.set(index);
                                let item = index.checked_sub(1).and_then(|i| items.get(i as usize));
                                clear(&main);
                                main.append(&picture(
                                    Some(item.map_or(svg.as_str(), |p| p.svg.as_str())),
                                    248,
                                ));
                                set_status(&image, &status, item.map(|p| p.fit));
                            }
                        };
                        picker.set_selected(panel.preset.get());
                        update(picker.selected());
                        picker.connect_selected_notify(move |p| update(p.selected()));
                        preview.append(&label(&dimensions(w, h), "heading"));
                        preview.append(&label(
                            &format!("{stitches} pontos · {colors} cores"),
                            "dim-label",
                        ));
                        preview.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                        let expander = gtk::Expander::new(Some("Comparar todos os bastidores"));
                        let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
                        list.set_margin_top(8);
                        for item in items.iter() {
                            list.append(&comparison_row(item));
                        }
                        let note = label(
                            "Contorno destacado: limite da área útil. A matriz está centralizada na orientação original; a rotação sugerida não altera o arquivo.",
                            "caption",
                        );
                        note.set_wrap(true);
                        list.append(&note);
                        expander.set_child(Some(&list));
                        expander.set_expanded(panel.compare.get());
                        let compare = panel.compare.clone();
                        expander.connect_expanded_notify(move |e| compare.set(e.is_expanded()));
                        preview.append(&expander);
                        *panel.expander.borrow_mut() = Some(expander);
                    }
                    Err(e) => {
                        preview.remove(&loading);
                        let hint = label(&e, "dim-label");
                        hint.set_wrap(true);
                        preview.append(&hint);
                    }
                }
            },
        );
    }
}

impl Ui {
    pub(super) fn sync_inspector(&self) {
        let items = {
            let state = self.state.borrow();
            let mut children = self.grid.selected_children();
            children.sort_by_key(|c| c.index());
            children
                .iter()
                .filter_map(|c| state.shown.get(c.index() as usize))
                .filter_map(|&i| state.entries.get(i))
                .map(|e| SelectionItem {
                    path: e.path.clone(),
                    metadata: e
                        .preview
                        .as_ref()
                        .map(|_| (e.width, e.height, e.stitches, e.colors)),
                    invalid: e.error.is_some(),
                })
                .collect()
        };
        self.inspector
            .select(items, self.inspector_toggle.is_active());
    }
    pub(super) fn inspect_hoops(&self) {
        if self.grid.selected_children().is_empty() {
            self.report("Selecione uma matriz para comparar bastidores.");
            return;
        }
        self.inspector_toggle.set_active(true);
        self.sync_inspector();
        self.inspector.open_comparison();
    }
    pub(super) fn inspect_path(&self, path: &std::path::Path) {
        let index = {
            let s = self.state.borrow();
            s.shown.iter().position(|&i| s.entries[i].path == path)
        };
        if let Some(child) = index.and_then(|i| self.grid.child_at_index(i as i32)) {
            self.grid.unselect_all();
            self.grid.select_child(&child);
            self.inspect_hoops();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(path: &str) -> SelectionItem {
        SelectionItem {
            path: path.into(),
            metadata: None,
            invalid: false,
        }
    }
    #[test]
    fn keeps_active_document_when_selection_changes() {
        let old = vec![item("a"), item("b"), item("c")];
        assert_eq!(retained_index(&old, 1, &[item("b"), item("c")]), 0);
        assert_eq!(retained_index(&old, 2, &[item("a"), item("b")]), 1);
        assert_eq!(retained_index(&old, 2, &[]), 0);
        assert_eq!(retained_index(&[], 0, &old), 0);
    }
}
