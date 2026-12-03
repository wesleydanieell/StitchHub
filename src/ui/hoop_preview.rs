use super::{Ui, clear, label, name, picture, result, work};
use crate::{
    hoops::{Fit, Hoop, Profile},
    pec::Design,
};
use adw::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct SelectionItem {
    path: PathBuf,
    metadata: Option<(u32, u32, usize, usize)>,
    job: Option<(i64, String, String)>,
    invalid: bool,
    revision: Option<(i64, i64, i64)>,
    timing: Option<crate::timing::Timing>,
    profile: Profile,
}

impl SelectionItem {
    pub(super) fn queued(job: &crate::queue::JobView) -> Self {
        Self {
            path: job.name.clone().into(),
            metadata: job.metadata,
            timing: job.timing,
            profile: job.profile,
            invalid: job.metadata.is_none(),
            revision: None,
            job: Some((job.id, job.host.clone(), job.state.clone())),
        }
    }
    fn read(&self) -> super::Outcome<Design> {
        if let Some((id, _, _)) = self.job.as_ref() {
            result(crate::queue::read_design(*id))
        } else {
            result(Design::read(&self.path))
        }
    }
    fn read_simulation(&self) -> super::Outcome<Design> {
        if let Some((id, _, _)) = self.job.as_ref() {
            result(crate::queue::read_simulation(*id))
        } else {
            result(Design::read_simulation(&self.path))
        }
    }
    fn same_document(&self, other: &Self) -> bool {
        match (&self.job, &other.job) {
            (Some((a, ..)), Some((b, ..))) => a == b,
            (None, None) => self.path == other.path,
            _ => false,
        }
    }
    fn source_label(&self) -> Option<String> {
        self.job
            .as_ref()
            .map(|(_, host, state)| format!("{} · {}", host, super::job_status(state)))
    }

    fn estimated_seconds(&self) -> Option<u64> {
        let (_, _, stitches, blocks) = self.metadata?;
        Some(self.timing?.estimate(stitches, blocks))
    }
    fn timing_label(&self) -> String {
        self.estimated_seconds().map_or_else(
            || "Tempo estimado: indisponível".into(),
            |s| format!("Bordado: ~{}", crate::timing::duration(s)),
        )
    }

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
                .position(|candidate| candidate.same_document(item))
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

fn hoop_fits(profile: Profile, w: u32, h: u32) -> Vec<Fit> {
    profile.hoops().iter().map(|hoop| hoop.fit(w, h)).collect()
}

fn compact_fit(fit: Option<Fit>) -> (&'static str, &'static str, &'static str) {
    match fit {
        Some(Fit::Fits) => ("Cabe", "emblem-ok-symbolic", "success"),
        Some(Fit::Rotated) => ("Girar 90°", "object-rotate-right-symbolic", "warning"),
        Some(Fit::TooLarge) => ("Não cabe", "dialog-error-symbolic", "error"),
        None => ("Indefinido", "dialog-question-symbolic", "dim-label"),
    }
}

struct FitCell {
    image: gtk::Image,
    status: gtk::Label,
}

impl FitCell {
    fn new(hoop: Hoop, pending: bool) -> (gtk::Box, Self) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 3);
        column.add_css_class("hoop-cell");
        column.set_hexpand(true);
        let size = label(&hoop_name(hoop).replace(" mm", ""), "caption");
        size.set_xalign(0.5);
        column.append(&size);
        let image = gtk::Image::from_icon_name(if pending {
            "content-loading-symbolic"
        } else {
            "dialog-question-symbolic"
        });
        image.set_pixel_size(16);
        let status = label(
            if pending { "Consultando" } else { "Indefinido" },
            "caption",
        );
        status.set_xalign(0.5);
        status.set_wrap(true);
        column.append(&image);
        column.append(&status);
        let cell = Self { image, status };
        (column, cell)
    }
    fn update(&self, fit: Option<Fit>) {
        let (text, symbol, class) = compact_fit(fit);
        self.image.set_icon_name(Some(symbol));
        self.image.add_css_class(class);
        self.status.set_text(text);
        self.status.add_css_class(class);
        let detail = fit
            .map(|f| fit_status(f).0)
            .unwrap_or("Não foi possível verificar a geometria");
        self.status.set_tooltip_text(Some(detail));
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
    summary_cancel: RefCell<Option<Arc<AtomicBool>>>,
}

impl Inspector {
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.add_css_class("inspector");
        widget.set_width_request(290);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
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
                summary_cancel: RefCell::new(None),
            }),
        };
        panel.message("Selecione uma matriz para visualizar suas propriedades.");
        panel
    }

    fn reset(&self) {
        self.state.expander.borrow_mut().take();
        if let Some(cancel) = self.state.summary_cancel.borrow_mut().take() {
            cancel.store(true, Ordering::Release);
        }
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

        let source = label(
            if items[0].job.is_some() {
                "Fila de transferências"
            } else {
                "Explorador e bibliotecas"
            },
            "caption",
        );
        self.content.append(&source);
        let preview = gtk::Box::new(gtk::Orientation::Vertical, 8);
        if items.len() > 1 {
            let documents = gtk::ListBox::new();
            documents.add_css_class("boxed-list");
            documents.add_css_class("inspector-documents");
            documents.set_selection_mode(gtk::SelectionMode::Single);
            documents.set_activate_on_single_click(true);
            let stack = gtk::Stack::new();
            stack.set_vhomogeneous(false);
            stack.set_hhomogeneous(true);
            let detail_page = gtk::Box::new(gtk::Orientation::Vertical, 8);
            let summary_page = gtk::Box::new(gtk::Orientation::Vertical, 8);
            stack.add_titled(&detail_page, Some("detail"), "Matriz");
            stack.add_titled(&summary_page, Some("summary"), "Seleção");
            let switcher = gtk::StackSwitcher::new();
            switcher.set_stack(Some(&stack));
            switcher.set_halign(gtk::Align::Center);
            self.content.append(&switcher);
            self.content.append(&stack);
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
            detail_page.append(&navigation);

            let update = {
                let panel = self.state.clone();
                let preview = preview.downgrade();
                // Button handlers hold weak references to their siblings.
                let counter = counter.downgrade();
                let previous = previous.downgrade();
                let next = next.downgrade();
                let documents = documents.downgrade();
                move |index: usize| {
                    let count = panel.current.borrow().len();
                    if index >= count {
                        return;
                    }
                    panel.active.set(index);
                    if let Some(list) = documents.upgrade() {
                        list.select_row(list.row_at_index(index as i32).as_ref());
                    }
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
            let update = Rc::new(update);
            {
                let update = update.clone();
                let state = self.state.clone();
                previous.connect_clicked(move |_| update(state.active.get().saturating_sub(1)));
            }
            {
                let state = self.state.clone();
                let update = update.clone();
                next.connect_clicked(move |_| update(state.active.get().saturating_add(1)));
            }
            detail_page.append(&preview);
            self.summary(&items, &documents, &summary_page);
            let scroll = self
                .widget
                .first_child()
                .and_downcast::<gtk::ScrolledWindow>()
                .map(|s| s.downgrade());
            let state = self.state.clone();
            let jump = update.clone();
            let stack = stack.downgrade();
            documents.connect_row_activated(move |_, row| {
                state.compare.set(true);
                jump(row.index() as usize);
                if let Some(stack) = stack.upgrade() {
                    stack.set_visible_child_name("detail");
                }
                if let Some(scroll) = scroll.as_ref().and_then(|s| s.upgrade()) {
                    scroll.vadjustment().set_value(0.);
                }
            });
            update(active);
        } else {
            self.state.show_active(&preview);
            self.content.append(&preview);
        }
    }

    fn summary(&self, items: &[SelectionItem], documents: &gtk::ListBox, page: &gtk::Box) {
        let overview = gtk::Box::new(gtk::Orientation::Vertical, 5);
        overview.add_css_class("inspector-summary");
        overview.append(&label(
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
        overview.append(&types);
        if known > 0 {
            overview.append(&label(&format!("{stitches} pontos no total"), "heading"));
            overview.append(&label(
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
            overview.append(&hint);
        }
        let estimated = items
            .iter()
            .filter_map(SelectionItem::estimated_seconds)
            .collect::<Vec<_>>();
        if !estimated.is_empty() {
            let text = label(
                &format!(
                    "Bordado somado: ~{} · {} de {} matrizes",
                    crate::timing::duration(estimated.iter().copied().sum()),
                    estimated.len(),
                    items.len()
                ),
                "heading",
            );
            text.set_wrap(true);
            overview.append(&text);
        }
        page.append(&overview);
        page.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        page.append(&label("Documentos", "heading"));
        let hint = label(
            "Bastidores em mm. Clique em uma matriz para abrir seus detalhes.",
            "caption",
        );
        hint.set_wrap(true);
        page.append(&hint);
        let mut checks = Vec::new();
        let mut cells = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let row = gtk::ListBoxRow::new();
            let body = gtk::Box::new(gtk::Orientation::Vertical, 5);
            body.set_margin_top(8);
            body.set_margin_bottom(8);
            body.set_margin_start(8);
            body.set_margin_end(8);
            let header = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            let title = label(&name(&item.path), "heading");
            title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            title.set_hexpand(true);
            title.set_tooltip_text(Some(&item.path.to_string_lossy()));
            header.append(&title);
            let open = super::icon(
                "go-next-symbolic",
                &format!("Ver detalhes de {}", name(&item.path)),
            );
            open.add_css_class("flat");
            open.add_css_class("inspector-detail-button");
            let list = documents.downgrade();
            let target = row.downgrade();
            open.connect_clicked(move |_| {
                if let (Some(list), Some(row)) = (list.upgrade(), target.upgrade()) {
                    list.emit_by_name::<()>("row-activated", &[&row]);
                }
            });
            header.append(&open);
            body.append(&header);
            let detail = match item.metadata {
                Some((w, h, s, c)) => {
                    format!("{}\n{s} pontos · {c} cores", dimensions(w, h))
                }
                None if item.invalid => "Arquivo inválido".into(),
                None => "Metadados indisponíveis".into(),
            };
            let detail = label(&detail, "dim-label");
            detail.set_wrap(true);
            body.append(&detail);
            body.append(&label(&item.timing_label(), "caption"));
            if let Some(source) = item.source_label() {
                let text = label(&source, "caption");
                text.set_wrap(true);
                body.append(&text);
            }
            let profile = label(item.profile.name(), "caption");
            profile.set_wrap(true);
            body.append(&profile);
            let pending =
                !item.invalid && item.metadata.is_some() && !item.profile.hoops().is_empty();
            let fits = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            fits.set_homogeneous(true);
            let indicators = item
                .profile
                .hoops()
                .iter()
                .map(|&hoop| {
                    let (widget, cell) = FitCell::new(hoop, pending);
                    fits.append(&widget);
                    cell
                })
                .collect::<Vec<_>>();
            body.append(&fits);
            row.set_child(Some(&body));
            documents.append(&row);
            cells.push(indicators);
            if pending {
                if item.job.is_some() {
                    let (w, h, _, _) = item.metadata.unwrap();
                    let fits = hoop_fits(item.profile, w, h);
                    for (cell, fit) in cells[index].iter().zip(fits) {
                        cell.update(Some(fit));
                    }
                } else {
                    checks.push((index, item.clone()));
                }
            }
        }
        page.append(documents);
        if checks.is_empty() {
            return;
        }
        // Verify geometry rather than trusting cached header dimensions alone.
        // One worker processes the selected files sequentially and publishes
        // individual results. Replacing the selection cancels obsolete checks.
        let cancel = Arc::new(AtomicBool::new(false));
        *self.state.summary_cancel.borrow_mut() = Some(cancel.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = cancel.clone();
        work(
            move || {
                for (index, item) in checks {
                    if worker_cancel.load(Ordering::Acquire) {
                        break;
                    }
                    let fits = item.read().ok().map(|d| {
                        let (w, h) = d.checked_dimensions();
                        hoop_fits(item.profile, w, h)
                    });
                    if tx.send((index, fits)).is_err() {
                        break;
                    }
                }
                Ok(())
            },
            |_| {},
        );
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
            if cancel.load(Ordering::Acquire) {
                return gtk::glib::ControlFlow::Break;
            }
            for _ in 0..64 {
                match rx.try_recv() {
                    Ok((index, fits)) => {
                        for (i, cell) in cells[index].iter().enumerate() {
                            cell.update(fits.as_ref().and_then(|f| f.get(i)).copied());
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        return gtk::glib::ControlFlow::Continue;
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        return gtk::glib::ControlFlow::Break;
                    }
                }
            }
            gtk::glib::ControlFlow::Continue
        });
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
        if let Some(source) = item.source_label() {
            let text = label(&source, "dim-label");
            text.set_wrap(true);
            preview.append(&text);
        }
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
        let panel = self.clone();
        let simulation_item = item.clone();
        let timing = item.timing;
        let format = item.format();
        let profile = item.profile;
        let preview = preview.clone();
        let loading = label("Carregando matriz…", "dim-label");
        preview.append(&loading);
        work(
            move || {
                (|| {
                    let d = item.read()?;
                    let (w, h) = d.checked_dimensions();
                    let previews = profile
                        .hoops()
                        .iter()
                        .copied()
                        .map(|hoop| {
                            let fit = hoop.fit(w, h);
                            Preview {
                                hoop,
                                fit,
                                svg: d.hoop_svg(hoop, fit),
                            }
                        })
                        .collect::<Vec<_>>();
                    Ok((
                        w,
                        h,
                        d.stitches,
                        d.colors,
                        d.custom_colors,
                        d.svg(),
                        previews,
                    ))
                })()
            },
            move |out| {
                if panel.generation.get() != request_id {
                    return;
                }
                match out {
                    Ok((w, h, stitches, colors, custom_colors, svg, items)) => {
                        preview.remove(&loading);
                        let title = label(profile.name(), "dim-label");
                        title.set_wrap(true);
                        preview.append(&title);
                        let names = std::iter::once("Sem bastidor".to_owned())
                            .chain(profile.hoops().iter().copied().map(hoop_name))
                            .collect::<Vec<_>>();
                        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
                        let picker = gtk::DropDown::from_strings(&refs);
                        picker.set_hexpand(true);
                        preview.append(&picker);

                        let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        let simulator = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        simulator.set_visible(false);
                        preview.append(&main);
                        preview.append(&simulator);
                        let line = gtk::Box::new(gtk::Orientation::Horizontal, 5);
                        let image = gtk::Image::new();
                        let status = label("", "");
                        status.set_wrap(true);
                        line.append(&image);
                        line.append(&status);
                        preview.append(&line);
                        let items = Rc::new(items);
                        let (canvas, draw) = super::viewport::static_preview();
                        main.append(&canvas);
                        let static_preview = main.downgrade();
                        let update = {
                            let items = items.clone();
                            let chosen = panel.preset.clone();
                            move |index: u32| {
                                chosen.set(index);
                                let item = index.checked_sub(1).and_then(|i| items.get(i as usize));
                                draw(item.map_or(svg.as_str(), |p| p.svg.as_str()));
                                set_status(&image, &status, item.map(|p| p.fit));
                            }
                        };
                        picker.set_selected(panel.preset.get().min(items.len() as u32));
                        update(picker.selected());
                        picker.connect_selected_notify(move |p| update(p.selected()));
                        let simulate = gtk::ToggleButton::with_label("Simular bordado");
                        simulate.add_css_class("flat");
                        preview.insert_child_after(&simulate, Some(&picker));
                        let simulation_loaded = Rc::new(Cell::new(false));
                        let simulator_weak = simulator.downgrade();
                        let picker_weak = picker.downgrade();
                        let owner = Rc::downgrade(&panel);
                        simulate.connect_toggled(move |button| {
                            let Some(simulator) = simulator_weak.upgrade() else {
                                return;
                            };
                            simulator.set_visible(button.is_active());
                            if let Some(main) = static_preview.upgrade() {
                                main.set_visible(!button.is_active());
                            }
                            if !button.is_active() || simulation_loaded.replace(true) {
                                return;
                            }
                            let loading = label("Preparando sequência…", "dim-label");
                            simulator.append(&loading);
                            let item = simulation_item.clone();
                            let simulator = simulator.downgrade();
                            let picker = picker_weak.clone();
                            let owner = owner.clone();
                            work(
                                move || item.read_simulation(),
                                move |out| {
                                    if owner
                                        .upgrade()
                                        .is_none_or(|state| state.generation.get() != request_id)
                                    {
                                        return;
                                    }
                                    let (Some(simulator), Some(picker)) =
                                        (simulator.upgrade(), picker.upgrade())
                                    else {
                                        return;
                                    };
                                    clear(&simulator);
                                    match out {
                                        Ok(d) => simulator
                                            .append(&super::simulation::build(d, &picker, profile)),
                                        Err(e) => {
                                            let hint = label(&e, "dim-label");
                                            hint.set_wrap(true);
                                            simulator.append(&hint);
                                        }
                                    }
                                },
                            );
                        });

                        preview.append(&label(&dimensions(w, h), "heading"));
                        preview.append(&label(
                            &format!("{stitches} pontos · {colors} cores"),
                            "dim-label",
                        ));
                        let color_source = if format == "VP3" {
                            "Cores: RGB original do VP3".into()
                        } else if format == "EXP" {
                            "Cores: ilustrativas (EXP)".into()
                        } else if format == "JEF" {
                            "Cores: paleta Janome JEF".into()
                        } else if format == "DST" {
                            if custom_colors == 0 {
                                "Cores: ilustrativas (DST)".into()
                            } else if custom_colors == colors {
                                "Cores: RGB do cabeçalho DST".into()
                            } else {
                                format!("Cores: {custom_colors} de {colors} blocos com RGB do DST")
                            }
                        } else if custom_colors == 0 {
                            "Cores: paleta PEC".to_owned()
                        } else if custom_colors == colors {
                            "Cores: RGB original do PES".to_owned()
                        } else {
                            format!("Cores: {custom_colors} de {colors} blocos com RGB original")
                        };
                        preview.append(&label(&color_source, "caption"));
                        let time = label(
                            &timing.map_or_else(
                                || "Tempo estimado: configure a máquina de destino".into(),
                                |p| {
                                    format!(
                                        "Bordado: ~{}",
                                        crate::timing::duration(p.estimate(stitches, colors))
                                    )
                                },
                            ),
                            "heading",
                        );
                        time.set_wrap(true);
                        time.set_tooltip_text(Some("Estimativa pela velocidade média e trocas de linha configuradas. Não inclui preparação, pausas ou variações de movimento."));
                        preview.append(&time);
                        if let Some(p) = timing {
                            preview.append(&label(
                                &format!("{} ppm · {} s/troca", p.ppm, p.change_seconds),
                                "caption",
                            ));
                        }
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
                        if !items.is_empty() {
                            preview.append(&expander);
                            *panel.expander.borrow_mut() = Some(expander);
                        }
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
            let from_queue = self.inspector_queue.get();
            let queue_selected = self.tray.selected_children();
            let grid_selected = self.grid.selected_children();
            if (from_queue && !queue_selected.is_empty()) || grid_selected.is_empty() {
                let mut children = queue_selected;
                children.sort_by_key(|c| c.index());
                children
                    .iter()
                    .filter_map(|c| state.jobs.get(c.index() as usize))
                    .filter_map(|id| state.job_details.get(id))
                    .cloned()
                    .collect()
            } else {
                let mut children = grid_selected;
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
                            .map(|_| (e.width.into(), e.height.into(), e.stitches, e.colors)),
                        job: None,
                        timing: self.machines.selected().and_then(|d| d.timing),
                        profile: self
                            .machines
                            .selected()
                            .map_or(Profile::Reference, |d| d.profile()),
                        invalid: e.error.is_some(),
                        revision: e.revision,
                    })
                    .collect()
            }
        };
        self.inspector
            .select(items, self.inspector_toggle.is_active());
    }
    pub(super) fn inspect_hoops(&self) {
        if self.grid.selected_children().is_empty() && self.tray.selected_children().is_empty() {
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
            self.inspector_queue.set(false);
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
            revision: None,
            job: None,
            timing: None,
            profile: Profile::Reference,
        }
    }
    #[test]
    fn summary_reports_each_hoop_separately() {
        assert_eq!(
            hoop_fits(Profile::Bp1530l, 1700, 1200),
            [Fit::TooLarge, Fit::Rotated, Fit::Rotated]
        );
        assert_eq!(
            hoop_fits(Profile::Bp1530l, 1200, 1700),
            [Fit::TooLarge, Fit::Fits, Fit::Fits]
        );
        assert_eq!(hoop_fits(Profile::Bp1530l, 3000, 3000), [Fit::TooLarge; 3]);
        assert_eq!(compact_fit(None).0, "Indefinido");
    }
    #[test]
    fn queue_items_with_same_name_keep_distinct_identity() {
        let mut a = item("a.pes");
        a.job = Some((1, "host".into(), "pending".into()));
        let mut b = a.clone();
        b.job.as_mut().unwrap().0 = 2;
        assert!(!a.same_document(&b));
        assert!(!a.same_document(&item("a.pes")));
        assert_eq!(retained_index(&[a.clone(), b.clone()], 1, &[b, a]), 0);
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
