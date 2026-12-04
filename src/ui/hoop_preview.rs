use super::{Ui, clear, label, name, picture, result, work};
use crate::{
    hoops::{Fit, Hoop},
    pec::Design,
};
use adw::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct SelectionItem {
    path: PathBuf,
    metadata: Option<(u32, u32, usize, usize)>,
    job: Option<(i64, String, String)>,
    invalid: bool,
    revision: Option<(i64, i64, i64)>,
    planning: crate::planning::Planning,
}

impl SelectionItem {
    pub(super) fn queued(
        job: &crate::queue::JobView,
        settings: &crate::planning::Settings,
    ) -> Self {
        Self {
            path: job.name.clone().into(),
            metadata: job.metadata,
            planning: settings.plan(job.profile, job.timing, job.profile.name().into()),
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
        Some(self.planning.timing?.estimate(stitches, blocks))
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

#[derive(Clone, Copy)]
struct Preview {
    hoop: Hoop,
    fit: Fit,
}

fn rasterize_preview(
    d: &Design,
    hoop: Option<Preview>,
    size: i32,
) -> Option<super::thumbnails::Pixels> {
    let svg = hoop.map_or_else(|| d.svg(), |p| d.hoop_svg(p.hoop, p.fit));
    super::thumbnails::rasterize(&svg, size)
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

fn smallest_compatible(items: &[Preview]) -> Option<Preview> {
    items
        .iter()
        .copied()
        .filter(|p| p.fit != Fit::TooLarge)
        .min_by_key(|p| {
            (
                p.fit != Fit::Fits,
                u64::from(p.hoop.width) * u64::from(p.hoop.height),
            )
        })
}

fn hoop_fits(hoops: &[Hoop], w: u32, h: u32) -> Vec<Fit> {
    hoops.iter().map(|hoop| hoop.fit(w, h)).collect()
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
    fn new(hoop: Hoop) -> (gtk::Box, Self) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 3);
        column.add_css_class("hoop-cell");
        column.set_hexpand(true);
        let size = label(&hoop.name().replace(" mm", ""), "caption");
        size.set_xalign(0.5);
        column.append(&size);
        let image = gtk::Image::from_icon_name("dialog-question-symbolic");
        image.set_pixel_size(16);
        let status = label("Indefinido", "caption");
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

fn comparison_row(item: &Preview, pixels: Option<super::thumbnails::Pixels>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.add_css_class("card");
    let image = picture(None, 84);
    if let Some(pixels) = pixels {
        image.set_paintable(Some(&pixels.texture()));
    }
    row.append(&image);
    let info = gtk::Box::new(gtk::Orientation::Vertical, 5);
    info.set_valign(gtk::Align::Center);
    info.set_hexpand(true);
    info.append(&label(&item.hoop.name(), "heading"));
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
    preset: Rc<Cell<Option<Hoop>>>,
    compare: Rc<Cell<bool>>,
    expander: RefCell<Option<gtk::Expander>>,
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
                preset: Rc::new(Cell::new(None)),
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
            let model = gtk::StringList::new(&[]);
            for item in &items {
                model.append(&name(&item.path));
            }
            let selection = gtk::SingleSelection::new(Some(model));
            let factory = gtk::SignalListItemFactory::new();
            let data = Rc::new(items.clone());
            factory.connect_bind(move |_, object| {
                let Some(row) = object.downcast_ref::<gtk::ListItem>() else {
                    return;
                };
                if let Some(item) = data.get(row.position() as usize) {
                    row.set_child(Some(&summary_row(item)));
                }
            });
            factory.connect_unbind(|_, object| {
                if let Some(row) = object.downcast_ref::<gtk::ListItem>() {
                    row.set_child(None::<&gtk::Widget>);
                }
            });
            let documents = gtk::ListView::new(Some(selection.clone()), Some(factory));
            documents.add_css_class("boxed-list");
            documents.add_css_class("inspector-documents");
            documents.set_single_click_activate(true);
            let stack = gtk::Stack::new();
            stack.set_transition_type(gtk::StackTransitionType::Crossfade);
            stack.set_transition_duration(150);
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
                let selection = selection.downgrade();
                move |index: usize| {
                    let count = panel.current.borrow().len();
                    if index >= count {
                        return;
                    }
                    panel.active.set(index);
                    if let Some(selection) = selection.upgrade() {
                        selection.set_selected(index as u32);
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
            documents.connect_activate(move |_, index| {
                state.compare.set(true);
                jump(index as usize);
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

    fn summary(&self, items: &[SelectionItem], documents: &gtk::ListView, page: &gtk::Box) {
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
            "Bastidores em mm, com base nos metadados catalogados. Clique em uma matriz para abrir seus detalhes.",
            "caption",
        );
        hint.set_wrap(true);
        page.append(&hint);
        // A bounded viewport lets ListView recycle rows instead of
        // allocating a grid of hoop widgets for every selected design.
        let list_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(320)
            .max_content_height(440)
            .propagate_natural_height(true)
            .child(documents)
            .build();
        page.append(&list_scroll);
    }
}

fn summary_row(item: &SelectionItem) -> gtk::Box {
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
    let profile = label(&item.planning.name, "caption");
    profile.set_wrap(true);
    body.append(&profile);

    // Indexed dimensions already include the decoded movement bounds.
    // These are snapshot estimates; opening a design and transfer preflight
    // still read the actual file/payload.
    let fits = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(4)
        .row_spacing(4)
        .build();
    let results = item
        .metadata
        .map(|(w, h, _, _)| hoop_fits(&item.planning.hoops, w, h));
    for (i, &hoop) in item.planning.hoops.iter().enumerate() {
        let (widget, cell) = FitCell::new(hoop);
        cell.update(results.as_ref().and_then(|r| r.get(i)).copied());
        fits.attach(&widget, (i % 3) as i32, (i / 3) as i32, 1, 1);
    }
    body.append(&fits);
    body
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
        let timing = item.planning.timing;
        let format = item.format();
        let planning = item.planning.clone();
        let preview = preview.clone();
        let loading = label("Carregando matriz…", "dim-label");
        preview.append(&loading);
        work(
            move || {
                let d = item.read()?;
                let (w, h) = d.checked_dimensions();
                Ok((d, w, h))
            },
            move |out| {
                if panel.generation.get() != request_id {
                    return;
                }
                match out {
                    Ok((d, w, h)) => {
                        let (stitches, colors, custom_colors) =
                            (d.stitches, d.colors, d.custom_colors);
                        let design = Arc::new(d);
                        let items = planning
                            .hoops
                            .iter()
                            .copied()
                            .map(|hoop| Preview {
                                hoop,
                                fit: hoop.fit(w, h),
                            })
                            .collect::<Vec<_>>();
                        preview.remove(&loading);
                        let title = label(&planning.name, "dim-label");
                        title.set_wrap(true);
                        preview.append(&title);
                        let names = std::iter::once("Sem bastidor".to_owned())
                            .chain(planning.hoops.iter().copied().map(|h| {
                                let name = h.name();
                                if planning.profile.hoops().contains(&h) {
                                    name
                                } else {
                                    format!("{name} (personalizado)")
                                }
                            }))
                            .collect::<Vec<_>>();
                        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
                        let picker = gtk::DropDown::from_strings(&refs);
                        picker.set_hexpand(true);
                        preview.append(&picker);
                        if let Some(best) = smallest_compatible(&items) {
                            let hint = label(
                                &format!(
                                    "Menor bastidor {}: {}",
                                    if best.fit == Fit::Fits {
                                        "na orientação atual"
                                    } else {
                                        "com rotação"
                                    },
                                    best.hoop.name()
                                ),
                                "caption",
                            );
                            hint.set_wrap(true);
                            preview.append(&hint);
                        } else if !items.is_empty() {
                            let hint =
                                label("Nenhum bastidor do perfil comporta esta matriz.", "warning");
                            hint.set_wrap(true);
                            preview.append(&hint);
                        }

                        let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        let simulator = gtk::Box::new(gtk::Orientation::Vertical, 0);
                        let views = gtk::Stack::new();
                        views.set_vhomogeneous(false);
                        views.set_transition_type(gtk::StackTransitionType::Crossfade);
                        views.set_transition_duration(150);
                        views.add_named(&main, Some("preview"));
                        views.add_named(&simulator, Some("simulation"));
                        preview.append(&views);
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
                        let views = views.downgrade();
                        let update = {
                            let items = items.clone();
                            let chosen = panel.preset.clone();
                            let owner = Rc::downgrade(&panel);
                            let design = design.clone();
                            let serial = Rc::new(Cell::new(0u64));
                            let draw = Rc::new(draw);
                            move |index: u32| {
                                let item = index
                                    .checked_sub(1)
                                    .and_then(|i| items.get(i as usize))
                                    .copied();
                                chosen.set(item.map(|p| p.hoop));
                                set_status(&image, &status, item.map(|p| p.fit));
                                draw(None);
                                let ticket = serial.get().wrapping_add(1);
                                serial.set(ticket);
                                let (design, draw, serial, owner) =
                                    (design.clone(), draw.clone(), serial.clone(), owner.clone());
                                work(
                                    move || Ok(rasterize_preview(&design, item, 1024)),
                                    move |out| {
                                        if serial.get() != ticket
                                            || owner
                                                .upgrade()
                                                .is_none_or(|p| p.generation.get() != request_id)
                                        {
                                            return;
                                        }
                                        if let Ok(pixels) = out {
                                            draw(pixels);
                                        }
                                    },
                                );
                            }
                        };
                        picker.set_selected(
                            panel
                                .preset
                                .get()
                                .and_then(|h| items.iter().position(|p| p.hoop == h))
                                .map_or(0, |i| i as u32 + 1),
                        );
                        update(picker.selected());
                        picker.connect_selected_notify(move |p| update(p.selected()));
                        let simulate = gtk::ToggleButton::with_label("Simular bordado");
                        simulate.add_css_class("flat");
                        preview.insert_child_after(&simulate, Some(&picker));
                        let simulation_loaded = Rc::new(Cell::new(false));
                        let simulator_weak = simulator.downgrade();
                        let picker_weak = picker.downgrade();
                        let owner = Rc::downgrade(&panel);
                        let hoops = planning.hoops.clone();
                        simulate.connect_toggled(move |button| {
                            let Some(simulator) = simulator_weak.upgrade() else {
                                return;
                            };
                            if let Some(views) = views.upgrade() {
                                views.set_visible_child_name(if button.is_active() {
                                    "simulation"
                                } else {
                                    "preview"
                                });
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
                            let hoops = hoops.clone();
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
                                            .append(&super::simulation::build(d, &picker, hoops)),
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
                                || "Tempo estimado: configure o perfil de máquina".into(),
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
                        if !items.is_empty() {
                            let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
                            list.set_margin_top(8);
                            expander.set_child(Some(&list));
                            let expanded = panel.compare.get();
                            let compare = panel.compare.clone();
                            let owner = Rc::downgrade(&panel);
                            let picker_weak = picker.downgrade();
                            let pending = Cell::new(false);
                            let list = list.downgrade();
                            expander.connect_expanded_notify(move |e|{
                                compare.set(e.is_expanded());
                                if !e.is_expanded() || pending.replace(true){return;}
                                let Some(list)=list.upgrade() else{return;};
                                list.append(&label("Preparando comparações…","dim-label"));
                                let (items,design,owner,list)=(items.as_ref().clone(),design.clone(),owner.clone(),list.downgrade());
                                let picker = picker_weak.clone();
                                work(move || Ok(items.into_iter().map(|p|(p,rasterize_preview(&design,Some(p),84))).collect::<Vec<_>>()),move |out|{
                                    if owner.upgrade().is_none_or(|p|p.generation.get()!=request_id){return;}
                                    let Some(list)=list.upgrade() else{return;};
                                    clear(&list);
                                    match out {
                                        Ok(rows)=>{
                                            for (i,(item,pixels)) in rows.into_iter().enumerate(){
                                                let button = gtk::Button::new();
                                                button.add_css_class("flat");
                                                button.set_tooltip_text(Some("Visualizar neste bastidor"));
                                                button.set_child(Some(&comparison_row(&item,pixels)));
                                                let picker = picker.clone();
                                                button.connect_clicked(move |_| {
                                                    if let Some(picker) = picker.upgrade() { picker.set_selected(i as u32 + 1); }
                                                });
                                                list.append(&button);
                                            }
                                            let note=label("Contorno destacado: limite da área útil. A matriz está centralizada na orientação original; a rotação sugerida não altera o arquivo.","caption");
                                            note.set_wrap(true);list.append(&note);
                                        }
                                        Err(e)=>list.append(&label(&e,"dim-label")),
                                    }
                                });
                            });
                            expander.set_expanded(expanded);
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
        if self.file_drag_active.get() {
            return;
        }
        if !self.inspector_toggle.is_active() {
            self.inspector.select(vec![], false);
            return;
        }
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
                let planning = state.preferences.planning.resolve(
                    self.machines.selected().as_ref(),
                    &self.machines.registered(),
                );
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
                        planning: planning.clone(),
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
    use crate::hoops::Profile;
    fn item(path: &str) -> SelectionItem {
        SelectionItem {
            path: path.into(),
            metadata: None,
            invalid: false,
            revision: None,
            job: None,
            planning: crate::planning::Settings::default().resolve(None, &[]),
        }
    }
    #[test]
    fn recommendation_prefers_current_orientation_then_smallest_area() {
        let make = |w, h, fit| Preview {
            hoop: Hoop {
                width: w,
                height: h,
            },
            fit,
        };
        let small_rotated = make(100, 200, Fit::Rotated);
        let large = make(300, 400, Fit::Fits);
        let small = make(200, 200, Fit::Fits);
        assert_eq!(
            smallest_compatible(&[large, small_rotated, small])
                .unwrap()
                .hoop,
            small.hoop
        );
        assert_eq!(
            smallest_compatible(&[small_rotated]).unwrap().fit,
            Fit::Rotated
        );
        assert!(smallest_compatible(&[make(10, 10, Fit::TooLarge)]).is_none());
    }

    #[test]
    fn active_and_hoop_previews_rasterize_independently() {
        let design = Design {
            width: 100,
            height: 100,
            colors: 1,
            custom_colors: 1,
            stitches: 2,
            jumps: 0,
            trims: 0,
            paths: vec![(0x123456, vec![(0, 0), (100, 100)])],
            sequence: vec![],
        };
        let hoop = Profile::Bp1530l.hoops()[0];
        assert!(rasterize_preview(&design, None, 84).is_some());
        assert!(
            rasterize_preview(
                &design,
                Some(Preview {
                    hoop,
                    fit: Fit::Fits
                }),
                84
            )
            .is_some()
        );
    }

    #[test]
    fn summary_reports_each_hoop_separately() {
        assert_eq!(
            hoop_fits(Profile::Bp1530l.hoops(), 1700, 1200),
            [
                Fit::TooLarge,
                Fit::TooLarge,
                Fit::TooLarge,
                Fit::Rotated,
                Fit::TooLarge,
                Fit::Rotated
            ]
        );
        assert_eq!(
            hoop_fits(Profile::Bp1530l.hoops(), 1200, 1700),
            [
                Fit::TooLarge,
                Fit::TooLarge,
                Fit::TooLarge,
                Fit::Fits,
                Fit::TooLarge,
                Fit::Fits
            ]
        );
        assert_eq!(
            hoop_fits(Profile::Bp1530l.hoops(), 3000, 3000),
            [Fit::TooLarge; 6]
        );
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
