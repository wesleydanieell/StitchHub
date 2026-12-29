use super::{Outcome, label, result, work};
use crate::{
    library::{Entry, Library},
    library_export::{
        CardSize, CatalogMode, DecorElement, DecorKind, Document, ImageAsset, Layout, OutputFormat,
        Preset, Style, element_bounds, export, page_size,
    },
};
use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf, gio, glib};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

type LayerRefresh = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

#[derive(Clone)]
pub(super) enum Source {
    Collection { root: PathBuf, name: String },
    Entries { title: String, entries: Vec<Entry> },
    Paths { title: String, paths: Vec<PathBuf> },
}

pub(super) fn open(ui: &super::Ui, source: Source) {
    super::clear(&ui.studio);
    ui.studio.set_visible(true);
    ui.toasts.set_sensitive(false);
    let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    let back = super::icon("go-previous-symbolic", "Voltar ao catálogo");
    back.add_css_class("flat");
    header.pack_start(&back);
    header.set_title_widget(Some(&adw::WindowTitle::new(
        "Estúdio do catálogo",
        "Monte e personalize o catálogo",
    )));
    let save = gtk::Button::with_label("Exportar…");
    save.add_css_class("suggested-action");
    save.set_sensitive(false);
    header.pack_end(&save);
    base.append(&header);
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    base.append(&body);
    ui.studio.append(&base);
    {
        let (studio, toasts) = (ui.studio.clone(), ui.toasts.clone());
        back.connect_clicked(move |_| {
            studio.set_visible(false);
            toasts.set_sensitive(true);
            super::clear(&studio);
        });
    }
    let loading = gtk::Spinner::new();
    loading.set_hexpand(true);
    loading.set_vexpand(true);
    loading.set_halign(gtk::Align::Center);
    loading.set_valign(gtk::Align::Center);
    loading.start();
    body.append(&loading);
    let window = ui.window.clone().upcast::<gtk::Window>();
    work(
        move || {
            let (title, entries) = match source {
                Source::Collection { root, name } => (
                    name,
                    result(Library::open().and_then(|db| db.entries(Some(&root))))?,
                ),
                Source::Entries { title, entries } => (title, entries),
                Source::Paths { title, paths } => (
                    title,
                    paths.into_iter().map(Entry::read).collect::<Vec<_>>(),
                ),
            };
            result(Document::new(title, entries).map(Arc::new))
        },
        move |out| {
            if body.root().is_none() {
                return;
            }
            body.remove(&loading);
            match out {
                Ok(document) => configure(&window, &body, &save, document),
                Err(e) => {
                    let message = adw::StatusPage::builder()
                        .icon_name("dialog-error-symbolic")
                        .title("Catálogo indisponível")
                        .description(e)
                        .hexpand(true)
                        .build();
                    body.append(&message);
                }
            }
        },
    );
}

fn configure(window: &gtk::Window, body: &gtk::Box, save: &gtk::Button, document: Arc<Document>) {
    let pane = gtk::Box::new(gtk::Orientation::Vertical, 8);
    pane.set_hexpand(true);
    pane.set_margin_top(12);
    pane.set_margin_bottom(12);
    pane.set_margin_start(12);
    pane.set_margin_end(12);
    let count_label = label(
        &format!(
            "{} de {} ativas no catálogo",
            document.included_count(),
            document.len()
        ),
        "heading",
    );
    count_label.set_hexpand(true);
    let include_all = gtk::Button::with_label("Incluir todas");
    include_all.add_css_class("flat");
    let exclude_all = gtk::Button::with_label("Excluir todas");
    exclude_all.add_css_class("flat");
    let selection_toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    selection_toolbar.append(&count_label);
    selection_toolbar.append(&include_all);
    selection_toolbar.append(&exclude_all);
    pane.append(&selection_toolbar);

    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .hexpand(true)
        .vexpand(true)
        .tooltip_text(
            "Clique para selecionar · Shift+clique seleciona um intervalo · Clique direito inclui ou exclui do catálogo",
        )
        .build();
    picture.set_margin_top(10);
    picture.set_margin_bottom(10);
    picture.set_margin_start(10);
    picture.set_margin_end(10);
    let overlay_area = gtk::DrawingArea::new();
    overlay_area.set_hexpand(true);
    overlay_area.set_vexpand(true);
    overlay_area.set_margin_top(10);
    overlay_area.set_margin_bottom(10);
    overlay_area.set_margin_start(10);
    overlay_area.set_margin_end(10);
    let frame = gtk::Overlay::new();
    frame.add_css_class("card");
    frame.set_child(Some(&picture));
    frame.add_overlay(&overlay_area);
    frame.set_measure_overlay(&overlay_area, false);
    let loading = gtk::Spinner::new();
    loading.set_halign(gtk::Align::Center);
    loading.set_valign(gtk::Align::Center);
    frame.add_overlay(&loading);
    pane.append(&frame);
    let message = label("", "dim-label");
    message.set_wrap(true);
    pane.append(&message);
    let status_label = label("", "dim-label");
    status_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status_label.set_tooltip_text(Some(
        "Clique para selecionar · Shift+clique seleciona um intervalo · Clique direito inclui ou exclui do catálogo",
    ));
    pane.append(&status_label);

    let default_columns = (document.len() as f64).sqrt().round().clamp(1., 4.) as usize;
    let default_layout = Layout::Grid {
        columns: default_columns,
        card_size: CardSize::Standard,
    };
    let pages = document.preview_page_count(default_layout).max(1);
    let navigation = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    navigation.set_halign(gtk::Align::Center);
    let previous = super::icon("go-previous-symbolic", "Página anterior");
    let next = super::icon("go-next-symbolic", "Próxima página");
    let index = gtk::SpinButton::with_range(1., pages as f64, 1.);
    index.update_property(&[gtk::accessible::Property::Label("Página da prévia")]);
    let total_label = label(&format!("/ {pages}"), "dim-label");
    navigation.append(&previous);
    navigation.append(&index);
    navigation.append(&total_label);
    navigation.append(&next);
    pane.append(&navigation);

    let format = gtk::DropDown::from_strings(&["PDF", "PNG", "JPG"]);
    let layout = gtk::DropDown::from_strings(&[
        "Catálogo em grade",
        "Catálogo em lista",
        "Uma matriz por página",
    ]);
    let columns = gtk::SpinButton::with_range(1., 6., 1.);
    columns.set_value(default_columns as f64);
    let card_size = gtk::DropDown::from_strings(&["Compacto", "Padrão", "Grande"]);
    card_size.set_selected(1);
    let mode = gtk::DropDown::from_strings(&["Para clientes", "Interno"]);
    format.set_valign(gtk::Align::Center);
    layout.set_valign(gtk::Align::Center);
    columns.set_valign(gtk::Align::Center);
    card_size.set_valign(gtk::Align::Center);
    mode.set_valign(gtk::Align::Center);
    let description = label("", "dim-label");
    description.set_wrap(true);
    let group = adw::PreferencesGroup::builder().title("Catálogo").build();
    let title_row = adw::EntryRow::builder()
        .title("Título do catálogo")
        .text(document.title())
        .build();
    group.add(&title_row);
    let price_row = adw::EntryRow::builder()
        .title("Valor por mil pontos (R$)")
        .build();
    group.add(&price_row);
    let mode_row = adw::ActionRow::builder()
        .title("Modo do catálogo")
        .activatable_widget(&mode)
        .build();
    mode_row.add_suffix(&mode);
    group.add(&mode_row);
    let format_row = adw::ActionRow::builder()
        .title("Formato")
        .activatable_widget(&format)
        .build();
    format_row.add_suffix(&format);
    group.add(&format_row);
    let layout_row = adw::ActionRow::builder()
        .title("Layout")
        .activatable_widget(&layout)
        .build();
    layout_row.add_suffix(&layout);
    group.add(&layout_row);
    let columns_row = adw::ActionRow::builder()
        .title("Colunas")
        .activatable_widget(&columns)
        .build();
    columns_row.add_suffix(&columns);
    group.add(&columns_row);
    let card_size_row = adw::ActionRow::builder()
        .title("Tamanho dos cards")
        .activatable_widget(&card_size)
        .build();
    card_size_row.add_suffix(&card_size);
    group.add(&card_size_row);
    let name_row = adw::EntryRow::builder()
        .title("Nome do arquivo")
        .text(format!("{}-catalogo", slug(&document.title())))
        .build();
    group.add(&name_row);
    let catalog_page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    catalog_page.set_margin_top(10);
    catalog_page.set_margin_bottom(12);
    catalog_page.set_margin_start(6);
    catalog_page.set_margin_end(6);
    catalog_page.append(&group);

    let style = Rc::new(RefCell::new(document.style()));
    let updating = Rc::new(Cell::new(false));
    let updating_element = Rc::new(Cell::new(false));
    let appearance_page = gtk::Box::new(gtk::Orientation::Vertical, 16);
    appearance_page.set_margin_top(10);
    appearance_page.set_margin_bottom(12);
    appearance_page.set_margin_start(6);
    appearance_page.set_margin_end(6);

    let preset_group = adw::PreferencesGroup::builder()
        .title("Predefinições")
        .build();
    let preset = gtk::DropDown::from_strings(
        &Preset::ALL
            .iter()
            .map(|preset| preset.label())
            .collect::<Vec<_>>(),
    );
    preset.set_valign(gtk::Align::Center);
    let preset_row = adw::ActionRow::builder()
        .title("Estilo pronto")
        .subtitle("Aplicar tema, elementos e posições")
        .activatable_widget(&preset)
        .build();
    preset_row.add_suffix(&preset);
    preset_group.add(&preset_row);
    appearance_page.append(&preset_group);

    let page_group = adw::PreferencesGroup::builder().title("Página").build();
    let (page_color_row, page_color) = color_row("Cor de fundo", style.borrow().page_background);
    page_group.add(&page_color_row);
    let (page_image_row, page_image_choose, page_image_remove) = image_row("Imagem de fundo");
    page_group.add(&page_image_row);
    appearance_page.append(&page_group);

    let card_group = adw::PreferencesGroup::builder()
        .title("Cards de matrizes")
        .build();
    let (card_color_row, card_color) = color_row("Fundo do card", style.borrow().card_background);
    card_group.add(&card_color_row);
    let (card_image_row, card_image_choose, card_image_remove) = image_row("Imagem do card");
    card_group.add(&card_image_row);
    let (preview_color_row, preview_color) =
        color_row("Fundo da imagem", style.borrow().preview_background);
    card_group.add(&preview_color_row);
    appearance_page.append(&card_group);

    let text_group = adw::PreferencesGroup::builder()
        .title("Textos e fontes")
        .build();
    let (text_color_row, text_color) = color_row("Cor dos títulos", style.borrow().text_color);
    text_group.add(&text_color_row);
    let (muted_color_row, muted_color) = color_row("Cor dos detalhes", style.borrow().muted_color);
    text_group.add(&muted_color_row);
    let (accent_color_row, accent_color) =
        color_row("Cor de destaque", style.borrow().accent_color);
    text_group.add(&accent_color_row);
    let title_font = gtk::DropDown::from_strings(FONT_FAMILIES);
    title_font.set_valign(gtk::Align::Center);
    title_font.set_selected(font_index(&style.borrow().title_font));
    let title_font_row = adw::ActionRow::builder()
        .title("Fonte dos títulos")
        .activatable_widget(&title_font)
        .build();
    title_font_row.add_suffix(&title_font);
    text_group.add(&title_font_row);
    let body_font = gtk::DropDown::from_strings(FONT_FAMILIES);
    body_font.set_valign(gtk::Align::Center);
    body_font.set_selected(font_index(&style.borrow().body_font));
    let body_font_row = adw::ActionRow::builder()
        .title("Fonte dos textos")
        .activatable_widget(&body_font)
        .build();
    body_font_row.add_suffix(&body_font);
    text_group.add(&body_font_row);
    appearance_page.append(&text_group);

    let element_page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    element_page.set_margin_top(10);
    element_page.set_margin_bottom(12);
    element_page.set_margin_start(6);
    element_page.set_margin_end(6);
    let element_hint = label(
        "Selecione uma decoração na pré-visualização ou na lista de camadas para editar, ou adicione uma nova.",
        "dim-label",
    );
    element_hint.set_wrap(true);
    element_page.append(&element_hint);
    let element_group = adw::PreferencesGroup::builder()
        .title("Elemento selecionado")
        .build();
    let element_kind = gtk::DropDown::from_strings(&DecorKind::ALL.map(|kind| kind.label()));
    element_kind.set_valign(gtk::Align::Center);
    let element_kind_row = adw::ActionRow::builder()
        .title("Tipo")
        .activatable_widget(&element_kind)
        .build();
    element_kind_row.add_suffix(&element_kind);
    element_group.add(&element_kind_row);
    let element_x = gtk::SpinButton::with_range(0., page_size().0, 1.);
    let element_y = gtk::SpinButton::with_range(0., page_size().1, 1.);
    let element_size = gtk::SpinButton::with_range(8., 180., 2.);
    let element_rotation = gtk::SpinButton::with_range(0., 360., 5.);
    let element_opacity = gtk::SpinButton::with_range(0., 100., 5.);
    for spin in [
        &element_x,
        &element_y,
        &element_size,
        &element_rotation,
        &element_opacity,
    ] {
        spin.set_valign(gtk::Align::Center);
        spin.set_digits(0);
    }
    for (title, spin) in [
        ("Posição X", &element_x),
        ("Posição Y", &element_y),
        ("Tamanho", &element_size),
        ("Rotação (graus)", &element_rotation),
        ("Opacidade (%)", &element_opacity),
    ] {
        let row = adw::ActionRow::builder()
            .title(title)
            .activatable_widget(spin)
            .build();
        row.add_suffix(spin);
        element_group.add(&row);
    }
    let (element_color_row, element_color) = color_row("Cor do elemento", 0x3584e4);
    element_group.add(&element_color_row);
    let element_above = adw::SwitchRow::builder()
        .title("Sobre o conteúdo")
        .subtitle("Desligado: fica atrás dos cards e textos")
        .build();
    element_group.add(&element_above);
    element_page.append(&element_group);
    let quick_group = adw::PreferencesGroup::builder()
        .title("Posição rápida")
        .build();
    let quick_buttons = gtk::FlowBox::new();
    quick_buttons.set_selection_mode(gtk::SelectionMode::None);
    quick_buttons.set_max_children_per_line(3);
    quick_buttons.set_homogeneous(true);
    quick_buttons.set_column_spacing(6);
    quick_buttons.set_row_spacing(6);
    let mut quick_actions = Vec::new();
    for (label_text, x_fraction, y_fraction) in [
        ("Centro", 0.5, 0.5),
        ("Topo esquerdo", 0.09, 0.07),
        ("Topo direito", 0.91, 0.07),
        ("Inferior esquerdo", 0.09, 0.93),
        ("Inferior direito", 0.91, 0.93),
    ] {
        let button = gtk::Button::with_label(label_text);
        button.add_css_class("flat");
        quick_buttons.append(&button);
        quick_actions.push((button, x_fraction, y_fraction));
    }
    quick_group.add(&quick_buttons);
    element_page.append(&quick_group);

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(120);
    stack.set_vexpand(true);
    stack.set_hhomogeneous(true);
    stack.set_vhomogeneous(false);
    let catalog_scroll = gtk::ScrolledWindow::new();
    catalog_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    catalog_scroll.set_child(Some(&catalog_page));
    let appearance_scroll = gtk::ScrolledWindow::new();
    appearance_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    appearance_scroll.set_child(Some(&appearance_page));
    let element_scroll = gtk::ScrolledWindow::new();
    element_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    element_scroll.set_child(Some(&element_page));
    stack.add_titled(&catalog_scroll, Some("catalog"), "Catálogo");
    stack.add_titled(&appearance_scroll, Some("appearance"), "Página");
    stack.add_titled(&element_scroll, Some("element"), "Elemento");
    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    switcher.set_halign(gtk::Align::Center);
    let side = gtk::Box::new(gtk::Orientation::Vertical, 10);
    side.set_margin_top(14);
    side.set_margin_bottom(12);
    side.set_margin_start(10);
    side.set_margin_end(10);
    side.set_width_request(345);
    side.append(&switcher);
    side.append(&stack);
    side.append(&description);

    let layers_panel = gtk::Box::new(gtk::Orientation::Vertical, 10);
    layers_panel.set_width_request(245);
    layers_panel.set_margin_top(14);
    layers_panel.set_margin_bottom(12);
    layers_panel.set_margin_start(10);
    layers_panel.set_margin_end(10);
    let layers_title = label("Camadas", "title-4");
    layers_panel.append(&layers_title);
    let layers_list = gtk::ListBox::new();
    layers_list.set_selection_mode(gtk::SelectionMode::None);
    layers_list.add_css_class("boxed-list");
    let layers_scroll = super::scroll(&layers_list);
    layers_panel.append(&layers_scroll);
    let add_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let add_kind = gtk::DropDown::from_strings(&DecorKind::ALL.map(|kind| kind.label()));
    add_kind.set_hexpand(true);
    add_kind.set_valign(gtk::Align::Center);
    let add_element = super::icon("list-add-symbolic", "Adicionar elemento");
    add_row.append(&add_kind);
    add_row.append(&add_element);
    layers_panel.append(&add_row);
    let add_image = gtk::Button::with_label("Adicionar imagem / SVG…");
    add_image.add_css_class("flat");
    layers_panel.append(&add_image);
    let layer_actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    layer_actions.set_halign(gtk::Align::Center);
    let duplicate_element = super::icon("edit-copy-symbolic", "Duplicar elemento");
    let remove_element = super::icon("edit-delete-symbolic", "Remover elemento");
    let raise_element = super::icon("go-up-symbolic", "Subir camada");
    let lower_element = super::icon("go-down-symbolic", "Descer camada");
    let send_bottom = super::icon("go-bottom-symbolic", "Enviar para o fundo");
    let send_top = super::icon("go-top-symbolic", "Trazer para o topo");
    for button in [
        &duplicate_element,
        &remove_element,
        &raise_element,
        &lower_element,
        &send_bottom,
        &send_top,
    ] {
        button.add_css_class("flat");
        layer_actions.append(button);
    }
    layers_panel.append(&layer_actions);

    body.append(&pane);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&layers_panel);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&side);

    let selected_layout = {
        let (layout, columns, card_size) = (
            layout.downgrade(),
            columns.downgrade(),
            card_size.downgrade(),
        );
        move || {
            let layout = layout.upgrade()?;
            let columns = columns.upgrade()?;
            let card_size = card_size.upgrade()?;
            Some(match layout.selected() {
                0 => Layout::Grid {
                    columns: columns.value_as_int().clamp(1, 6) as usize,
                    card_size: match card_size.selected() {
                        0 => CardSize::Compact,
                        1 => CardSize::Standard,
                        _ => CardSize::Large,
                    },
                },
                1 => Layout::List,
                _ => Layout::Single,
            })
        }
    };
    let selected_format = |format: &gtk::DropDown| {
        [OutputFormat::Pdf, OutputFormat::Png, OutputFormat::Jpg]
            .get(format.selected() as usize)
            .copied()
            .unwrap_or(OutputFormat::Pdf)
    };
    let describe = {
        let (format, layout, columns_row, card_size_row, description, document) = (
            format.downgrade(),
            layout.downgrade(),
            columns_row.downgrade(),
            card_size_row.downgrade(),
            description.downgrade(),
            document.clone(),
        );
        let selected_layout = selected_layout.clone();
        move || {
            let (Some(format), Some(layout), Some(description), Some(layout_value)) = (
                format.upgrade(),
                layout.upgrade(),
                description.upgrade(),
                selected_layout(),
            ) else {
                return;
            };
            if let Some(row) = columns_row.upgrade() {
                row.set_visible(layout.selected() == 0);
            }
            if let Some(row) = card_size_row.upgrade() {
                row.set_visible(layout.selected() == 0);
            }
            if document.included_count() == 0 {
                description.set_text("Selecione ao menos uma matriz para o catálogo.");
                return;
            }
            let format = selected_format(&format);
            let pages = document.page_count(layout_value).max(1);
            description.set_text(&match (layout_value, format) {
                (Layout::Grid { .. } | Layout::List, OutputFormat::Pdf) => format!(
                    "Um PDF de {pages} {} com o catálogo.",
                    if pages == 1 { "página" } else { "páginas" }
                ),
                (Layout::Grid { .. } | Layout::List, _) => format!(
                    "Uma pasta com {pages} {} .{}, uma por página.",
                    if pages == 1 { "imagem" } else { "imagens" },
                    format.extension()
                ),
                (Layout::Single, OutputFormat::Pdf) => {
                    format!("Um PDF com {pages} páginas, uma matriz por página.")
                }
                (Layout::Single, _) => format!(
                    "Uma pasta com {pages} {} .{}, uma por matriz.",
                    if pages == 1 { "imagem" } else { "imagens" },
                    format.extension()
                ),
            });
        }
    };

    let request = Rc::new(Cell::new(0u64));
    let selected_items = Rc::new(RefCell::new(HashSet::<usize>::new()));
    let anchor = Rc::new(Cell::new(None::<usize>));
    let selected_element = Rc::new(Cell::new(None::<usize>));
    let preview_page = Rc::new(Cell::new(0usize));
    let preview_layout = Rc::new(Cell::new(default_layout));
    let texture_cache = Rc::new(RefCell::new(
        HashMap::<(u64, Layout, usize), gdk::Texture>::new(),
    ));
    {
        let (document, selected_items, anchor, selected_element, preview_page, preview_layout) = (
            document.clone(),
            selected_items.clone(),
            anchor.clone(),
            selected_element.clone(),
            preview_page.clone(),
            preview_layout.clone(),
        );
        overlay_area.set_draw_func(move |_, cr, width, height| {
            let layout = preview_layout.get();
            let page = preview_page.get();
            let (page_width, page_height) = page_size();
            let (width, height) = (f64::from(width), f64::from(height));
            let scale = (width / page_width).min(height / page_height);
            if scale <= 0. {
                return;
            }
            let offset_x = (width - page_width * scale) / 2.;
            let offset_y = (height - page_height * scale) / 2.;
            let _ = cr.save();
            cr.translate(offset_x, offset_y);
            cr.scale(scale, scale);
            let selected = selected_items.borrow();
            let selected = selected.iter().copied().collect::<Vec<_>>();
            let _ = document.draw_overlays(cr, layout, page, &selected, anchor.get());
            let _ = document.draw_elements_preview(cr, selected_element.get());
            let _ = cr.restore();
        });
    }
    let redraw_base = {
        let document = document.clone();
        let selected_layout = selected_layout.clone();
        let request = request.clone();
        let preview_page = preview_page.clone();
        let preview_layout = preview_layout.clone();
        let texture_cache = texture_cache.clone();
        let (picture, loading, message, index) = (
            picture.downgrade(),
            loading.downgrade(),
            message.downgrade(),
            index.downgrade(),
        );
        let (overlay_area, previous, next) = (
            overlay_area.downgrade(),
            previous.downgrade(),
            next.downgrade(),
        );
        let prefetch_busy = Rc::new(Cell::new(false));
        Rc::new(move || {
            let (Some(index), Some(layout)) = (index.upgrade(), selected_layout()) else {
                return;
            };
            let pages = document.preview_page_count(layout).max(1);
            let page = (index.value_as_int() as usize)
                .saturating_sub(1)
                .min(pages - 1);
            preview_page.set(page);
            preview_layout.set(layout);
            if let Some(button) = previous.upgrade() {
                button.set_sensitive(page > 0);
            }
            if let Some(button) = next.upgrade() {
                button.set_sensitive(page + 1 < pages);
            }
            if let Some(area) = overlay_area.upgrade() {
                area.queue_draw();
            }
            let generation = document.preview_generation();
            let key = (generation, layout, page);
            if let Some(texture) = texture_cache.borrow().get(&key).cloned() {
                if let Some(picture) = picture.upgrade() {
                    picture.set_paintable(Some(&texture));
                }
                if let Some(spinner) = loading.upgrade() {
                    spinner.stop();
                }
                if let Some(message) = message.upgrade() {
                    message.set_visible(false);
                }
                return;
            }
            if let Some(spinner) = loading.upgrade() {
                spinner.start();
            }
            let token = request.get() + 1;
            request.set(token);
            let (request, picture, loading, message, document, texture_cache, prefetch_busy) = (
                request.clone(),
                picture.clone(),
                loading.clone(),
                message.clone(),
                document.clone(),
                texture_cache.clone(),
                prefetch_busy.clone(),
            );
            glib::timeout_add_local_once(Duration::from_millis(10), move || {
                if request.get() != token || picture.upgrade().is_none() {
                    return;
                }
                let document_worker = document.clone();
                work(
                    move || result(document_worker.preview_base(layout, page)),
                    move |out| {
                        if request.get() != token {
                            return;
                        }
                        if let Some(spinner) = loading.upgrade() {
                            spinner.stop();
                        }
                        let Some(picture) = picture.upgrade() else {
                            return;
                        };
                        match out.and_then(|png| {
                            gdk::Texture::from_bytes(&glib::Bytes::from_owned(png.as_ref().clone()))
                                .map_err(|error| error.to_string())
                        }) {
                            Ok(texture) => {
                                picture.set_paintable(Some(&texture));
                                texture_cache
                                    .borrow_mut()
                                    .insert((generation, layout, page), texture);
                                if let Some(message) = message.upgrade() {
                                    message.set_visible(false);
                                }
                                if page + 1 < pages
                                    && !prefetch_busy.get()
                                    && !texture_cache.borrow().contains_key(&(
                                        generation,
                                        layout,
                                        page + 1,
                                    ))
                                {
                                    prefetch_busy.set(true);
                                    let (worker_document, busy) =
                                        (document.clone(), prefetch_busy.clone());
                                    let cache = texture_cache.clone();
                                    work(
                                        move || {
                                            result(worker_document.preview_base(layout, page + 1))
                                        },
                                        move |out| {
                                            busy.set(false);
                                            if document.preview_generation() != generation {
                                                return;
                                            }
                                            if let Ok(png) = out
                                                && let Ok(texture) = gdk::Texture::from_bytes(
                                                    &glib::Bytes::from_owned(png.as_ref().clone()),
                                                )
                                            {
                                                cache.borrow_mut().insert(
                                                    (generation, layout, page + 1),
                                                    texture,
                                                );
                                            }
                                        },
                                    );
                                }
                            }
                            Err(error) => {
                                picture.set_paintable(gdk::Paintable::NONE);
                                if let Some(message) = message.upgrade() {
                                    message.set_text(&error);
                                    message.set_visible(true);
                                }
                            }
                        }
                    },
                );
            });
        })
    };
    let refresh_base = {
        let texture_cache = texture_cache.clone();
        let redraw_base = redraw_base.clone();
        Rc::new(move || {
            texture_cache.borrow_mut().clear();
            redraw_base();
        })
    };
    let sync = {
        let (document, selected_layout, describe) =
            (document.clone(), selected_layout.clone(), describe.clone());
        let (index, total_label, count_label, status_label, save, overlay_area) = (
            index.downgrade(),
            total_label.downgrade(),
            count_label.downgrade(),
            status_label.downgrade(),
            save.downgrade(),
            overlay_area.downgrade(),
        );
        let selected_items = selected_items.clone();
        let anchor = anchor.clone();
        Rc::new(move || {
            let Some(layout) = selected_layout() else {
                return;
            };
            let included = document.included_count();
            if let Some(label) = count_label.upgrade() {
                label.set_text(&format!(
                    "{included} de {} ativas no catálogo",
                    document.len()
                ));
            }
            if let Some(save) = save.upgrade() {
                save.set_sensitive(included > 0);
            }
            if let Some(label) = status_label.upgrade() {
                let selected = selected_items.borrow();
                let text = if selected.is_empty() {
                    "Clique em uma matriz para selecionar. Shift+clique seleciona um intervalo; clique direito inclui ou exclui do catálogo.".into()
                } else if selected.len() == 1 {
                    let focus = *selected.iter().next().unwrap();
                    match document.summary(focus) {
                        Some(summary) => {
                            let state = if summary.included {
                                "Ativa no catálogo"
                            } else {
                                "Excluída do catálogo"
                            };
                            let value = summary
                                .value
                                .map(|value| format!(" · {value}"))
                                .unwrap_or_default();
                            let page = document
                                .page_of(layout, focus)
                                .map(|page| format!(" · página {}", page + 1))
                                .unwrap_or_default();
                            format!("Em foco: {}{value} · {state}{page}", summary.title)
                        }
                        None => "Nenhuma matriz selecionada".into(),
                    }
                } else {
                    let active = selected
                        .iter()
                        .filter(|&&index| document.is_included(index))
                        .count();
                    let reference = anchor
                        .get()
                        .and_then(|focus| document.summary(focus).map(|summary| (focus, summary)))
                        .map(|(focus, summary)| {
                            let page = document
                                .page_of(layout, focus)
                                .map(|page| format!(" · página {}", page + 1))
                                .unwrap_or_default();
                            format!(" · referência: {}{page}", summary.title)
                        })
                        .unwrap_or_default();
                    format!(
                        "{} matrizes selecionadas ({active} ativas, {} excluídas){reference}",
                        selected.len(),
                        selected.len() - active
                    )
                };
                label.set_text(&text);
                label.set_tooltip_text(Some(&text));
            }
            let pages = document.preview_page_count(layout).max(1);
            if let (Some(index), Some(total_label)) = (index.upgrade(), total_label.upgrade()) {
                let current = index.value_as_int().clamp(1, pages as i32);
                if (index.adjustment().upper() - pages as f64).abs() > f64::EPSILON {
                    index.set_range(1., pages as f64);
                }
                if index.value_as_int() != current {
                    index.set_value(current as f64);
                }
                total_label.set_text(&format!("/ {pages}"));
            }
            describe();
            if let Some(area) = overlay_area.upgrade() {
                area.queue_draw();
            }
        })
    };
    let apply_style = {
        let (document, style, sync, refresh_base) = (
            document.clone(),
            style.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        Rc::new(move || {
            let base_changed = document.set_style(style.borrow().clone());
            sync();
            if base_changed {
                refresh_base();
            }
        })
    };
    let sync_controls = {
        let style = style.clone();
        let updating = updating.clone();
        let page_color = page_color.clone();
        let card_color = card_color.clone();
        let preview_color = preview_color.clone();
        let text_color = text_color.clone();
        let muted_color = muted_color.clone();
        let accent_color = accent_color.clone();
        let title_font = title_font.clone();
        let body_font = body_font.clone();
        let mode = mode.clone();
        let page_image_row = page_image_row.clone();
        let page_image_remove = page_image_remove.clone();
        let card_image_row = card_image_row.clone();
        let card_image_remove = card_image_remove.clone();
        Rc::new(move || {
            updating.set(true);
            let current = style.borrow().clone();
            page_color.set_rgba(&hex_to_rgba(current.page_background));
            card_color.set_rgba(&hex_to_rgba(current.card_background));
            preview_color.set_rgba(&hex_to_rgba(current.preview_background));
            text_color.set_rgba(&hex_to_rgba(current.text_color));
            muted_color.set_rgba(&hex_to_rgba(current.muted_color));
            accent_color.set_rgba(&hex_to_rgba(current.accent_color));
            title_font.set_selected(font_index(&current.title_font));
            body_font.set_selected(font_index(&current.body_font));
            mode.set_selected(match current.mode {
                CatalogMode::Client => 0,
                CatalogMode::Internal => 1,
            });
            page_image_row.set_subtitle(if current.page_image.is_some() {
                "Imagem selecionada"
            } else {
                "Nenhuma imagem"
            });
            card_image_row.set_subtitle(if current.card_image.is_some() {
                "Imagem selecionada"
            } else {
                "Nenhuma imagem"
            });
            page_image_remove.set_sensitive(current.page_image.is_some());
            card_image_remove.set_sensitive(current.card_image.is_some());
            updating.set(false);
        })
    };
    let sync_element = {
        let (style, selected_element, updating_element) = (
            style.clone(),
            selected_element.clone(),
            updating_element.clone(),
        );
        let element_hint = element_hint.clone();
        let element_group = element_group.clone();
        let quick_group = quick_group.clone();
        let element_kind = element_kind.clone();
        let element_x = element_x.clone();
        let element_y = element_y.clone();
        let element_size = element_size.clone();
        let element_rotation = element_rotation.clone();
        let element_opacity = element_opacity.clone();
        let element_color = element_color.clone();
        let element_above = element_above.clone();
        Rc::new(move || {
            let Some(index) = selected_element.get() else {
                element_hint.set_text(
                    "Selecione uma decoração na pré-visualização ou na lista de camadas para editar, ou adicione uma nova.",
                );
                element_group.set_sensitive(false);
                quick_group.set_sensitive(false);
                return;
            };
            let element = style.borrow().elements.get(index).cloned();
            let Some(element) = element else {
                selected_element.set(None);
                element_group.set_sensitive(false);
                quick_group.set_sensitive(false);
                return;
            };
            element_hint
                .set_text("Arraste o elemento na pré-visualização ou ajuste os valores abaixo.");
            element_group.set_sensitive(true);
            quick_group.set_sensitive(true);
            updating_element.set(true);
            element_kind.set_selected(kind_index(element.kind));
            element_x.set_value(element.x);
            element_y.set_value(element.y);
            element_size.set_value(element.size);
            element_rotation.set_value(element.rotation);
            element_opacity.set_value(element.opacity * 100.);
            element_color.set_rgba(&hex_to_rgba(element.color));
            element_above.set_active(element.above_content);
            updating_element.set(false);
        })
    };
    let refresh_layers_cell: LayerRefresh = Rc::new(RefCell::new(None));
    let refresh_layers_impl = {
        let (style, selected_element, sync_element, layers_list) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            layers_list.clone(),
        );
        let (
            duplicate_element,
            remove_element,
            raise_element,
            lower_element,
            send_bottom,
            send_top,
        ) = (
            duplicate_element.clone(),
            remove_element.clone(),
            raise_element.clone(),
            lower_element.clone(),
            send_bottom.clone(),
            send_top.clone(),
        );
        let stack = stack.clone();
        let overlay_area = overlay_area.downgrade();
        let refresh_handle = Rc::downgrade(&refresh_layers_cell);
        Rc::new(move || {
            while let Some(child) = layers_list.first_child() {
                layers_list.remove(&child);
            }
            let current = style.borrow().clone();
            let append_heading = |text: &str| {
                let heading = label(text, "dim-label");
                heading.set_halign(gtk::Align::Start);
                heading.set_margin_start(6);
                heading.set_margin_top(8);
                layers_list.append(&heading);
            };
            let append_element = |index: usize, element: &DecorElement| {
                let row = adw::ActionRow::builder()
                    .title(element.kind.label())
                    .subtitle(if element.above_content {
                        "Acima do conteúdo"
                    } else {
                        "No fundo · atrás do conteúdo"
                    })
                    .build();
                row.set_activatable(true);
                if element.kind == DecorKind::Image {
                    row.add_prefix(&gtk::Image::from_icon_name("image-x-generic-symbolic"));
                } else {
                    row.add_prefix(&element_swatch(element.color));
                }
                if selected_element.get() == Some(index) {
                    row.add_suffix(&gtk::Image::from_icon_name("emblem-ok-symbolic"));
                }
                let (selected_element, sync_element, stack, overlay_area) = (
                    selected_element.clone(),
                    sync_element.clone(),
                    stack.clone(),
                    overlay_area.clone(),
                );
                let refresh_handle = refresh_handle.clone();
                row.connect_activated(move |_| {
                    selected_element.set(Some(index));
                    sync_element();
                    if let Some(area) = overlay_area.upgrade() {
                        area.queue_draw();
                    }
                    stack.set_visible_child_name("element");
                    let refresh_handle = refresh_handle.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(cell) = refresh_handle.upgrade()
                            && let Some(refresh) = cell.borrow().as_ref().cloned()
                        {
                            refresh();
                        }
                    });
                });
                layers_list.append(&row);
            };

            let above = current
                .elements
                .iter()
                .enumerate()
                .filter(|(_, element)| element.above_content)
                .collect::<Vec<_>>();
            let below = current
                .elements
                .iter()
                .enumerate()
                .filter(|(_, element)| !element.above_content)
                .collect::<Vec<_>>();
            if !above.is_empty() {
                append_heading("Acima do conteúdo");
                for (index, element) in above.iter().rev() {
                    append_element(*index, element);
                }
            }
            let content = adw::ActionRow::builder()
                .title("Conteúdo do catálogo")
                .subtitle("Cabeçalho, matrizes e rodapé")
                .build();
            content.add_prefix(&gtk::Image::from_icon_name("view-grid-symbolic"));
            layers_list.append(&content);
            append_heading("Fundo");
            for (index, element) in below.iter().rev() {
                append_element(*index, element);
            }
            let background = adw::ActionRow::builder()
                .title("Fundo da página")
                .subtitle(if current.page_image.is_some() {
                    "Base do catálogo · imagem"
                } else {
                    "Base do catálogo · cor sólida"
                })
                .build();
            background.add_prefix(&gtk::Image::from_icon_name("image-x-generic-symbolic"));
            layers_list.append(&background);

            let selected = selected_element
                .get()
                .filter(|index| *index < current.elements.len());
            for button in [
                &duplicate_element,
                &remove_element,
                &raise_element,
                &lower_element,
                &send_bottom,
                &send_top,
            ] {
                button.set_sensitive(selected.is_some());
            }
        })
    };
    *refresh_layers_cell.borrow_mut() = Some(refresh_layers_impl);
    let refresh_layers: Rc<dyn Fn()> = {
        let cell = refresh_layers_cell.clone();
        Rc::new(move || {
            let callback = cell.borrow().as_ref().cloned();
            if let Some(callback) = callback {
                callback();
            }
        })
    };

    {
        let (document, sync) = (document.clone(), sync.clone());
        include_all.connect_clicked(move |_| {
            document.set_all_included(true);
            sync();
        });
    }
    {
        let (document, sync) = (document.clone(), sync.clone());
        exclude_all.connect_clicked(move |_| {
            document.set_all_included(false);
            sync();
        });
    }
    let add_image_element: Rc<dyn Fn()> = {
        let (style, selected_element, sync_element, refresh_layers, apply_style, stack) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
            apply_style.clone(),
            stack.clone(),
        );
        let window_weak = window.downgrade();
        Rc::new(move || {
            let Some(window) = window_weak.upgrade() else {
                return;
            };
            let dialog = gtk::FileDialog::builder()
                .title("Adicionar imagem ou SVG")
                .build();
            let (style, selected_element, sync_element, refresh_layers, apply_style, stack, window) = (
                style.clone(),
                selected_element.clone(),
                sync_element.clone(),
                refresh_layers.clone(),
                apply_style.clone(),
                stack.clone(),
                window.clone(),
            );
            let parent_window = window.clone();
            dialog.open(Some(&parent_window), gio::Cancellable::NONE, move |out| {
                if let Ok(file) = out
                    && let Some(path) = file.path()
                {
                    match load_image_asset(&path) {
                        Ok(asset) => {
                            let (page_width, page_height) = page_size();
                            let mut element = DecorElement::new(
                                DecorKind::Image,
                                page_width / 2.,
                                page_height / 2.,
                                112.,
                                style.borrow().accent_color,
                                1.,
                                false,
                            );
                            element.image = Some(Arc::new(asset));
                            let index = {
                                let mut current = style.borrow_mut();
                                current.elements.push(element);
                                current.elements.len() - 1
                            };
                            selected_element.set(Some(index));
                            sync_element();
                            refresh_layers();
                            apply_style();
                            stack.set_visible_child_name("element");
                        }
                        Err(error) => notice(&window, "Não foi possível carregar a imagem", &error),
                    }
                }
            });
        })
    };
    {
        let image_callback = add_image_element.clone();
        add_image.connect_clicked(move |_| image_callback());
    }
    {
        let (style, selected_element, sync_element, refresh_layers, apply_style, stack) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
            apply_style.clone(),
            stack.clone(),
        );
        let image_callback = add_image_element.clone();
        add_element.connect_clicked(move |_| {
            let kind = DecorKind::ALL
                .get(add_kind.selected() as usize)
                .copied()
                .unwrap_or(DecorKind::Star);
            if kind == DecorKind::Image {
                image_callback();
                return;
            }
            let (page_width, page_height) = page_size();
            let accent = style.borrow().accent_color;
            let mut current = style.borrow_mut();
            current.elements.push(DecorElement::new(
                kind,
                page_width / 2.,
                page_height / 2.,
                48.,
                accent,
                0.85,
                false,
            ));
            let index = current.elements.len() - 1;
            drop(current);
            selected_element.set(Some(index));
            sync_element();
            refresh_layers();
            apply_style();
            stack.set_visible_child_name("element");
        });
    }
    {
        let (style, selected_element, sync_element, refresh_layers, apply_style) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
            apply_style.clone(),
        );
        duplicate_element.connect_clicked(move |_| {
            let Some(index) = selected_element.get() else {
                return;
            };
            let mut current = style.borrow_mut();
            let Some(element) = current.elements.get(index).cloned() else {
                return;
            };
            let mut copy = element;
            copy.x = (copy.x + 14.).min(page_size().0);
            copy.y = (copy.y + 14.).min(page_size().1);
            current.elements.insert(index + 1, copy);
            drop(current);
            selected_element.set(Some(index + 1));
            sync_element();
            refresh_layers();
            apply_style();
        });
    }
    {
        let (style, selected_element, sync_element, refresh_layers, apply_style) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
            apply_style.clone(),
        );
        remove_element.connect_clicked(move |_| {
            let Some(index) = selected_element.get() else {
                return;
            };
            let mut current = style.borrow_mut();
            if index >= current.elements.len() {
                return;
            }
            current.elements.remove(index);
            let next = if current.elements.is_empty() {
                None
            } else {
                Some(index.min(current.elements.len() - 1))
            };
            drop(current);
            selected_element.set(next);
            sync_element();
            refresh_layers();
            apply_style();
        });
    }
    for (button, direction) in [(&raise_element, -1isize), (&lower_element, 1isize)] {
        let (style, selected_element, sync_element, refresh_layers, apply_style) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
            apply_style.clone(),
        );
        button.connect_clicked(move |_| {
            let Some(index) = selected_element.get() else {
                return;
            };
            let next = {
                let mut current = style.borrow_mut();
                if direction < 0 {
                    move_element_up(&mut current, index)
                } else {
                    move_element_down(&mut current, index)
                }
            };
            if let Some(next) = next {
                selected_element.set(Some(next));
                sync_element();
                refresh_layers();
                apply_style();
            }
        });
    }
    for (button, to_top) in [(&send_bottom, false), (&send_top, true)] {
        let (style, selected_element, sync_element, refresh_layers, apply_style) = (
            style.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
            apply_style.clone(),
        );
        button.connect_clicked(move |_| {
            let Some(index) = selected_element.get() else {
                return;
            };
            let next = {
                let mut current = style.borrow_mut();
                if to_top {
                    send_element_to_top(&mut current, index)
                } else {
                    send_element_to_bottom(&mut current, index)
                }
            };
            if let Some(next) = next {
                selected_element.set(Some(next));
                sync_element();
                refresh_layers();
                apply_style();
            }
        });
    }
    {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(1);
        let (
            document,
            selected_layout,
            area_weak,
            index,
            anchor,
            selected_items,
            sync,
            selected_element,
            sync_element,
            refresh_layers,
        ) = (
            document.clone(),
            selected_layout.clone(),
            overlay_area.downgrade(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync.clone(),
            selected_element.clone(),
            sync_element.clone(),
            refresh_layers.clone(),
        );
        gesture.connect_pressed(move |gesture, _, x, y| {
            let (Some(layout), Some(area), Some(index)) =
                (selected_layout(), area_weak.upgrade(), index.upgrade())
            else {
                return;
            };
            let (width, height) = (f64::from(area.width()), f64::from(area.height()));
            if width <= 0. || height <= 0. {
                return;
            }
            let (page_width, page_height) = page_size();
            let scale = (width / page_width).min(height / page_height);
            if scale <= 0. {
                return;
            }
            let offset_x = (width - page_width * scale) / 2.;
            let offset_y = (height - page_height * scale) / 2.;
            let page_x = (x - offset_x) / scale;
            let page_y = (y - offset_y) / scale;
            if !(0. ..=page_width).contains(&page_x) || !(0. ..=page_height).contains(&page_y) {
                return;
            }
            if let Some((element, _)) =
                element_selection_hit(&document, selected_element.get(), page_x, page_y)
            {
                selected_element.set(Some(element));
                sync_element();
                refresh_layers();
                area.queue_draw();
                return;
            }
            if let Some(element) = document.element_at(page_x, page_y) {
                selected_element.set(Some(element));
                sync_element();
                refresh_layers();
                area.queue_draw();
                return;
            }
            let page = index.value_as_int().max(1) as usize - 1;
            let Some(item) = document.hit_test(layout, page, page_x, page_y) else {
                return;
            };
            let state = gesture.current_event_state();
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
            let mut selection = selected_items.borrow_mut();
            if shift {
                let start = anchor.get().unwrap_or(item);
                if !ctrl {
                    selection.clear();
                }
                let (low, high) = if start <= item {
                    (start, item)
                } else {
                    (item, start)
                };
                for position in low..=high {
                    selection.insert(position);
                }
                if anchor.get().is_none() {
                    anchor.set(Some(item));
                }
            } else if ctrl {
                if !selection.remove(&item) {
                    selection.insert(item);
                }
                anchor.set(Some(item));
            } else {
                selection.clear();
                selection.insert(item);
                anchor.set(Some(item));
            }
            drop(selection);
            sync();
        });
        overlay_area.add_controller(gesture);
    }
    {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(3);
        let (document, selected_layout, area_weak, index, anchor, selected_items, sync) = (
            document.clone(),
            selected_layout.clone(),
            overlay_area.downgrade(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync.clone(),
        );
        gesture.connect_pressed(move |_, _, x, y| {
            let (Some(layout), Some(area), Some(index)) =
                (selected_layout(), area_weak.upgrade(), index.upgrade())
            else {
                return;
            };
            let (width, height) = (f64::from(area.width()), f64::from(area.height()));
            if width <= 0. || height <= 0. {
                return;
            }
            let (page_width, page_height) = page_size();
            let scale = (width / page_width).min(height / page_height);
            if scale <= 0. {
                return;
            }
            let offset_x = (width - page_width * scale) / 2.;
            let offset_y = (height - page_height * scale) / 2.;
            let page_x = (x - offset_x) / scale;
            let page_y = (y - offset_y) / scale;
            if !(0. ..=page_width).contains(&page_x) || !(0. ..=page_height).contains(&page_y) {
                return;
            }
            let page = index.value_as_int().max(1) as usize - 1;
            let Some(item) = document.hit_test(layout, page, page_x, page_y) else {
                return;
            };
            let targets = {
                let mut selection = selected_items.borrow_mut();
                if !selection.contains(&item) {
                    selection.clear();
                    selection.insert(item);
                    anchor.set(Some(item));
                }
                selection.iter().copied().collect::<Vec<_>>()
            };
            sync();
            let pop = gtk::Popover::new();
            pop.set_parent(&area);
            pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
            let include_label = if targets.len() > 1 {
                format!("Incluir seleção ({})", targets.len())
            } else {
                "Incluir no catálogo".into()
            };
            let targets_include = targets.clone();
            let (include_doc, include_sync) = (document.clone(), sync.clone());
            super::file_actions::menu_item(
                &menu,
                &pop,
                "list-add-symbolic",
                &include_label,
                move || {
                    for &index in &targets_include {
                        include_doc.set_included(index, true);
                    }
                    include_sync();
                },
            );
            let exclude_label = if targets.len() > 1 {
                format!("Excluir seleção ({})", targets.len())
            } else {
                "Excluir do catálogo".into()
            };
            let targets_exclude = targets.clone();
            let (exclude_doc, exclude_sync) = (document.clone(), sync.clone());
            super::file_actions::menu_item(
                &menu,
                &pop,
                "list-remove-symbolic",
                &exclude_label,
                move || {
                    for &index in &targets_exclude {
                        exclude_doc.set_included(index, false);
                    }
                    exclude_sync();
                },
            );
            super::file_actions::menu_separator(&menu);
            let (selected_clear, anchor_clear, sync_clear) =
                (selected_items.clone(), anchor.clone(), sync.clone());
            super::file_actions::menu_item(
                &menu,
                &pop,
                "edit-clear-symbolic",
                "Limpar seleção",
                move || {
                    selected_clear.borrow_mut().clear();
                    anchor_clear.set(None);
                    sync_clear();
                },
            );
            pop.set_child(Some(&menu));
            pop.connect_closed(|popover| {
                if popover.parent().is_some() {
                    popover.unparent();
                }
            });
            pop.popup();
        });
        overlay_area.add_controller(gesture);
    }
    {
        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        let drag_state = Rc::new(RefCell::new(None::<ElementDragState>));
        drag.connect_drag_begin({
            let (document, area_weak, style, selected_element, sync_element, refresh_layers, stack) = (
                document.clone(),
                overlay_area.downgrade(),
                style.clone(),
                selected_element.clone(),
                sync_element.clone(),
                refresh_layers.clone(),
                stack.clone(),
            );
            let drag_state = drag_state.clone();
            move |_, start_x, start_y| {
                let Some(area) = area_weak.upgrade() else {
                    return;
                };
                let (width, height) = (f64::from(area.width()), f64::from(area.height()));
                if width <= 0. || height <= 0. {
                    return;
                }
                let (page_width, page_height) = page_size();
                let scale = (width / page_width).min(height / page_height);
                if scale <= 0. {
                    return;
                }
                let offset_x = (width - page_width * scale) / 2.;
                let offset_y = (height - page_height * scale) / 2.;
                let page_x = (start_x - offset_x) / scale;
                let page_y = (start_y - offset_y) / scale;
                if !(0. ..=page_width).contains(&page_x)
                    || !(0. ..=page_height).contains(&page_y)
                {
                    return;
                }
                let hit = element_selection_hit(
                    &document,
                    selected_element.get(),
                    page_x,
                    page_y,
                )
                .or_else(|| {
                    document
                        .element_at(page_x, page_y)
                        .map(|index| (index, ElementHandle::Move))
                });
                let Some((index, handle)) = hit else {
                    *drag_state.borrow_mut() = None;
                    return;
                };
                let Some(element) = style.borrow().elements.get(index).cloned() else {
                    return;
                };
                let mode = match handle {
                    ElementHandle::Move => ElementDragMode::Move {
                        origin_x: element.x,
                        origin_y: element.y,
                    },
                    ElementHandle::Resize => ElementDragMode::Resize {
                        origin_size: element.size,
                        start_distance: (page_x - element.x)
                            .abs()
                            .max((page_y - element.y).abs())
                            .max(1.),
                    },
                    ElementHandle::Rotate => ElementDragMode::Rotate {
                        origin_rotation: element.rotation,
                        start_angle: (page_y - element.y).atan2(page_x - element.x),
                    },
                };
                *drag_state.borrow_mut() = Some(ElementDragState {
                    index,
                    mode,
                    start_x: page_x,
                    start_y: page_y,
                    scale,
                });
                selected_element.set(Some(index));
                sync_element();
                refresh_layers();
                stack.set_visible_child_name("element");
                area.queue_draw();
            }
        });
        drag.connect_drag_update({
            let (style, drag_state, sync_element, apply_style) = (
                style.clone(),
                drag_state.clone(),
                sync_element.clone(),
                apply_style.clone(),
            );
            move |_, offset_x, offset_y| {
                let Some(state) = *drag_state.borrow() else {
                    return;
                };
                let dx = offset_x / state.scale;
                let dy = offset_y / state.scale;
                let current_x = state.start_x + dx;
                let current_y = state.start_y + dy;
                let (page_width, page_height) = page_size();
                let changed = {
                    let mut current = style.borrow_mut();
                    if let Some(element) = current.elements.get_mut(state.index) {
                        match state.mode {
                            ElementDragMode::Move { origin_x, origin_y } => {
                                element.x = (origin_x + dx).clamp(4., page_width - 4.);
                                element.y = (origin_y + dy).clamp(4., page_height - 4.);
                            }
                            ElementDragMode::Resize {
                                origin_size,
                                start_distance,
                            } => {
                                let distance = (current_x - element.x)
                                    .abs()
                                    .max((current_y - element.y).abs())
                                    .max(1.);
                                element.size =
                                    (origin_size * distance / start_distance).clamp(8., 180.);
                            }
                            ElementDragMode::Rotate {
                                origin_rotation,
                                start_angle,
                            } => {
                                let angle = (current_y - element.y).atan2(current_x - element.x);
                                element.rotation = (origin_rotation
                                    + (angle - start_angle).to_degrees())
                                .rem_euclid(360.);
                            }
                        }
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    sync_element();
                    apply_style();
                }
            }
        });
        drag.connect_drag_end({
            let drag_state = drag_state.clone();
            move |_, _, _| {
                *drag_state.borrow_mut() = None;
            }
        });
        overlay_area.add_controller(drag);
    }
    {
        let keys = gtk::EventControllerKey::new();
        let (window_weak, document, index, anchor, selected_items, sync) = (
            window.downgrade(),
            document.clone(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync.clone(),
        );
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(window) = window_weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let editing = gtk::prelude::GtkWindowExt::focus(&window)
                .is_some_and(|widget| widget.is::<gtk::Text>() || widget.is::<gtk::Entry>());
            if editing {
                return glib::Propagation::Proceed;
            }
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
            match (ctrl, shift, key) {
                (true, false, gdk::Key::a | gdk::Key::A) => {
                    let total = document.len();
                    let mut selection = selected_items.borrow_mut();
                    selection.clear();
                    selection.extend(0..total);
                    if anchor.get().is_none() && total > 0 {
                        anchor.set(Some(0));
                    }
                    drop(selection);
                    sync();
                    glib::Propagation::Stop
                }
                (true, true, gdk::Key::a | gdk::Key::A) => {
                    selected_items.borrow_mut().clear();
                    anchor.set(None);
                    sync();
                    glib::Propagation::Stop
                }
                (false, _, gdk::Key::Page_Up) => {
                    if let Some(index) = index.upgrade() {
                        index.set_value(index.value() - 1.);
                    }
                    glib::Propagation::Stop
                }
                (false, _, gdk::Key::Page_Down) => {
                    if let Some(index) = index.upgrade() {
                        index.set_value(index.value() + 1.);
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(keys);
    }
    {
        let (document, sync, refresh_base) = (document.clone(), sync.clone(), refresh_base.clone());
        price_row.connect_changed(move |row| match parse_price(row.text().as_str()) {
            Ok(price) => {
                row.remove_css_class("error");
                document.set_price_per_thousand(price);
                sync();
                refresh_base();
            }
            Err(()) => row.add_css_class("error"),
        });
    }
    {
        let (document, sync, refresh_base) = (document.clone(), sync.clone(), refresh_base.clone());
        title_row.connect_changed(move |row| {
            document.set_title(row.text().as_str());
            sync();
            refresh_base();
        });
    }
    {
        let (sync, redraw_base, selected_layout) =
            (sync.clone(), redraw_base.clone(), selected_layout.clone());
        layout.connect_selected_notify(move |_| {
            if selected_layout().is_some() {
                sync();
                redraw_base();
            }
        });
    }
    {
        let (sync, redraw_base) = (sync.clone(), redraw_base.clone());
        columns.connect_value_changed(move |_| {
            sync();
            redraw_base();
        });
    }
    {
        let (sync, redraw_base) = (sync.clone(), redraw_base.clone());
        card_size.connect_selected_notify(move |_| {
            sync();
            redraw_base();
        });
    }
    {
        let describe = describe.clone();
        format.connect_selected_notify(move |_| describe());
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        mode.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            style.borrow_mut().mode = match dropdown.selected() {
                0 => CatalogMode::Client,
                _ => CatalogMode::Internal,
            };
            apply_style();
        });
    }
    {
        let (
            style,
            updating,
            sync_controls,
            apply_style,
            refresh_layers,
            sync_element,
            selected_element,
        ) = (
            style.clone(),
            updating.clone(),
            sync_controls.clone(),
            apply_style.clone(),
            refresh_layers.clone(),
            sync_element.clone(),
            selected_element.clone(),
        );
        preset.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            let Some(preset) = Preset::ALL.get(dropdown.selected() as usize).copied() else {
                return;
            };
            let mode = style.borrow().mode;
            let reset = preset.style(mode);
            let has_elements = !reset.elements.is_empty();
            *style.borrow_mut() = reset;
            selected_element.set(if has_elements { Some(0) } else { None });
            sync_controls();
            sync_element();
            refresh_layers();
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        page_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            style.borrow_mut().page_background = color_to_hex(&button.rgba());
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        card_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            style.borrow_mut().card_background = color_to_hex(&button.rgba());
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        preview_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            style.borrow_mut().preview_background = color_to_hex(&button.rgba());
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        text_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            style.borrow_mut().text_color = color_to_hex(&button.rgba());
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        muted_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            style.borrow_mut().muted_color = color_to_hex(&button.rgba());
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        accent_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            style.borrow_mut().accent_color = color_to_hex(&button.rgba());
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        title_font.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            if let Some(family) = FONT_FAMILIES.get(dropdown.selected() as usize) {
                style.borrow_mut().title_font = (*family).into();
                apply_style();
            }
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        body_font.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            if let Some(family) = FONT_FAMILIES.get(dropdown.selected() as usize) {
                style.borrow_mut().body_font = (*family).into();
                apply_style();
            }
        });
    }
    {
        let (style, selected_element, updating_element, apply_style, refresh_layers) = (
            style.clone(),
            selected_element.clone(),
            updating_element.clone(),
            apply_style.clone(),
            refresh_layers.clone(),
        );
        element_kind.connect_selected_notify(move |dropdown| {
            if updating_element.get() {
                return;
            }
            let Some(index) = selected_element.get() else {
                return;
            };
            let changed = if let Some(kind) = DecorKind::ALL.get(dropdown.selected() as usize) {
                if let Some(element) = style.borrow_mut().elements.get_mut(index) {
                    element.kind = *kind;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                apply_style();
                refresh_layers();
            }
        });
    }
    macro_rules! element_spin {
        ($spin:expr, $field:ident, $scale:expr, $max:expr, $wrap:expr) => {{
            let (style, selected_element, updating_element, apply_style) = (
                style.clone(),
                selected_element.clone(),
                updating_element.clone(),
                apply_style.clone(),
            );
            $spin.connect_value_changed(move |spin| {
                if updating_element.get() {
                    return;
                }
                let Some(index) = selected_element.get() else {
                    return;
                };
                if let Some(element) = style.borrow_mut().elements.get_mut(index) {
                    let value = (spin.value() * $scale).clamp(0., $max);
                    element.$field = value;
                    $wrap;
                }
                apply_style();
            });
        }};
    }
    element_spin!(element_x, x, 1., page_size().0, {});
    element_spin!(element_y, y, 1., page_size().1, {});
    element_spin!(element_size, size, 1., 180., {});
    element_spin!(element_rotation, rotation, 1., 360., {});
    element_spin!(element_opacity, opacity, 0.01, 1., {});
    {
        let (style, selected_element, updating_element, apply_style, refresh_layers) = (
            style.clone(),
            selected_element.clone(),
            updating_element.clone(),
            apply_style.clone(),
            refresh_layers.clone(),
        );
        element_color.connect_rgba_notify(move |button| {
            if updating_element.get() {
                return;
            }
            let Some(index) = selected_element.get() else {
                return;
            };
            let changed = if let Some(element) = style.borrow_mut().elements.get_mut(index) {
                element.color = color_to_hex(&button.rgba());
                true
            } else {
                false
            };
            if changed {
                apply_style();
                refresh_layers();
            }
        });
    }
    {
        let (style, selected_element, updating_element, sync_element, apply_style, refresh_layers) = (
            style.clone(),
            selected_element.clone(),
            updating_element.clone(),
            sync_element.clone(),
            apply_style.clone(),
            refresh_layers.clone(),
        );
        element_above.connect_active_notify(move |row| {
            if updating_element.get() {
                return;
            }
            let Some(index) = selected_element.get() else {
                return;
            };
            let next = {
                let mut current = style.borrow_mut();
                set_element_layer(&mut current, index, row.is_active())
            };
            if let Some(next) = next {
                selected_element.set(Some(next));
                sync_element();
                apply_style();
                refresh_layers();
            }
        });
    }
    for (button, x_fraction, y_fraction) in quick_actions {
        let (style, selected_element, apply_style, sync_element) = (
            style.clone(),
            selected_element.clone(),
            apply_style.clone(),
            sync_element.clone(),
        );
        button.connect_clicked(move |_| {
            let Some(index) = selected_element.get() else {
                return;
            };
            let (page_width, page_height) = page_size();
            let changed = if let Some(element) = style.borrow_mut().elements.get_mut(index) {
                let half = element.size.max(28.) / 2.;
                element.x = (page_width * x_fraction).clamp(half, page_width - half);
                element.y = (page_height * y_fraction).clamp(half, page_height - half);
                true
            } else {
                false
            };
            if changed {
                apply_style();
                sync_element();
            }
        });
    }
    {
        let (style, window_weak, updating, sync_controls, apply_style) = (
            style.clone(),
            window.downgrade(),
            updating.clone(),
            sync_controls.clone(),
            apply_style.clone(),
        );
        page_image_choose.connect_clicked(move |_| {
            choose_image(
                &window_weak,
                style.clone(),
                updating.clone(),
                sync_controls.clone(),
                apply_style.clone(),
                true,
            );
        });
    }
    {
        let (style, window_weak, updating, sync_controls, apply_style) = (
            style.clone(),
            window.downgrade(),
            updating.clone(),
            sync_controls.clone(),
            apply_style.clone(),
        );
        card_image_choose.connect_clicked(move |_| {
            choose_image(
                &window_weak,
                style.clone(),
                updating.clone(),
                sync_controls.clone(),
                apply_style.clone(),
                false,
            );
        });
    }
    {
        let (style, sync_controls, apply_style, refresh_layers) = (
            style.clone(),
            sync_controls.clone(),
            apply_style.clone(),
            refresh_layers.clone(),
        );
        page_image_remove.connect_clicked(move |_| {
            style.borrow_mut().page_image = None;
            sync_controls();
            refresh_layers();
            apply_style();
        });
    }
    {
        let (style, sync_controls, apply_style) =
            (style.clone(), sync_controls.clone(), apply_style.clone());
        card_image_remove.connect_clicked(move |_| {
            style.borrow_mut().card_image = None;
            sync_controls();
            apply_style();
        });
    }
    {
        let redraw_base = redraw_base.clone();
        index.connect_value_changed(move |_| redraw_base());
    }
    for (button, delta) in [(&previous, -1.), (&next, 1.)] {
        let index = index.downgrade();
        button.connect_clicked(move |_| {
            if let Some(index) = index.upgrade() {
                index.set_value(index.value() + delta);
            }
        });
    }
    sync_controls();
    sync_element();
    refresh_layers();
    sync();
    redraw_base();
    let weak = window.downgrade();
    save.connect_clicked(move |_| {
        let (Some(window), Some(layout)) = (weak.upgrade(), selected_layout()) else {
            return;
        };
        let window = window;
        let format = selected_format(&format);
        let name = name_row.text().to_string();
        let picker = gtk::FileDialog::builder().title("Pasta de destino").build();
        let (parent, document) = (window.clone(), document.clone());
        picker.select_folder(
            Some(&window),
            gio::Cancellable::NONE,
            move |out| match out {
                Ok(folder) => match folder.path() {
                    Some(folder) => run(&parent, document, folder, name, format, layout),
                    None => notice(&parent, "Escolha uma pasta local", ""),
                },
                Err(e)
                    if !e.matches(gtk::DialogError::Dismissed)
                        && !e.matches(gtk::DialogError::Cancelled) =>
                {
                    notice(
                        &parent,
                        "Não foi possível escolher o destino",
                        &e.to_string(),
                    );
                }
                Err(_) => {}
            },
        );
    });
}

const FONT_FAMILIES: &[&str] = &[
    "Sans",
    "Serif",
    "Monospace",
    "Cantarell",
    "DejaVu Sans",
    "DejaVu Serif",
    "Liberation Sans",
    "Noto Sans",
];

fn font_index(family: &str) -> u32 {
    FONT_FAMILIES
        .iter()
        .position(|candidate| candidate.eq_ignore_ascii_case(family))
        .unwrap_or(0) as u32
}

fn kind_index(kind: DecorKind) -> u32 {
    DecorKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .unwrap_or(0) as u32
}

fn element_swatch(color: u32) -> gtk::DrawingArea {
    let swatch = gtk::DrawingArea::new();
    swatch.set_content_width(16);
    swatch.set_content_height(16);
    swatch.set_valign(gtk::Align::Center);
    swatch.set_draw_func(move |_, cr, width, height| {
        cr.set_source_rgb(
            f64::from((color >> 16) & 255) / 255.,
            f64::from((color >> 8) & 255) / 255.,
            f64::from(color & 255) / 255.,
        );
        cr.rectangle(0., 0., f64::from(width), f64::from(height));
        let _ = cr.fill();
    });
    swatch
}

#[derive(Clone, Copy)]
enum ElementHandle {
    Move,
    Resize,
    Rotate,
}

#[derive(Clone, Copy)]
enum ElementDragMode {
    Move {
        origin_x: f64,
        origin_y: f64,
    },
    Resize {
        origin_size: f64,
        start_distance: f64,
    },
    Rotate {
        origin_rotation: f64,
        start_angle: f64,
    },
}

#[derive(Clone, Copy)]
struct ElementDragState {
    index: usize,
    mode: ElementDragMode,
    start_x: f64,
    start_y: f64,
    scale: f64,
}

fn element_selection_hit(
    document: &Document,
    selected: Option<usize>,
    x: f64,
    y: f64,
) -> Option<(usize, ElementHandle)> {
    let index = selected?;
    let elements = document.style().elements;
    let element = elements.get(index)?;
    let (left, top, right, bottom) = element_bounds(element);
    let pad = 4.;
    let (left, top, right, bottom) = (left - pad, top - pad, right + pad, bottom + pad);
    let rotate_x = (left + right) / 2.;
    let rotate_y = top - 20.;
    if (x - rotate_x).powi(2) + (y - rotate_y).powi(2) <= 11. * 11. {
        return Some((index, ElementHandle::Rotate));
    }
    for (corner_x, corner_y) in [(left, top), (right, top), (left, bottom), (right, bottom)] {
        if (x - corner_x).abs() <= 8. && (y - corner_y).abs() <= 8. {
            return Some((index, ElementHandle::Resize));
        }
    }
    if x >= left && x <= right && y >= top && y <= bottom {
        return Some((index, ElementHandle::Move));
    }
    None
}

fn join_layers(below: Vec<DecorElement>, above: Vec<DecorElement>) -> Vec<DecorElement> {
    below.into_iter().chain(above).collect()
}

fn locate_element(
    elements: &[DecorElement],
    index: usize,
) -> (Vec<DecorElement>, Vec<DecorElement>, bool, usize) {
    let mut below = Vec::new();
    let mut above = Vec::new();
    let mut layer_above = false;
    let mut position = 0;
    for (current, element) in elements.iter().enumerate() {
        if element.above_content {
            if current == index {
                layer_above = true;
                position = above.len();
            }
            above.push(element.clone());
        } else {
            if current == index {
                layer_above = false;
                position = below.len();
            }
            below.push(element.clone());
        }
    }
    (below, above, layer_above, position)
}

fn move_element_up(style: &mut Style, index: usize) -> Option<usize> {
    if index >= style.elements.len() {
        return None;
    }
    let (mut below, mut above, in_above, position) = locate_element(&style.elements, index);
    let selected = if in_above {
        if position + 1 < above.len() {
            above.swap(position, position + 1);
            below.len() + position + 1
        } else {
            style.elements = join_layers(below, above);
            return None;
        }
    } else if position + 1 < below.len() {
        below.swap(position, position + 1);
        position + 1
    } else {
        let mut moved = below.remove(position);
        moved.above_content = true;
        above.insert(0, moved);
        below.len()
    };
    style.elements = join_layers(below, above);
    Some(selected)
}

fn move_element_down(style: &mut Style, index: usize) -> Option<usize> {
    if index >= style.elements.len() {
        return None;
    }
    let (mut below, mut above, in_above, position) = locate_element(&style.elements, index);
    let selected = if in_above {
        if position > 0 {
            above.swap(position, position - 1);
            below.len() + position - 1
        } else {
            let mut moved = above.remove(position);
            // Cross the content boundary downwards: this element becomes the
            // topmost element of the background layer.
            moved.above_content = false;
            below.push(moved);
            below.len() - 1
        }
    } else if position > 0 {
        below.swap(position, position - 1);
        position - 1
    } else {
        style.elements = join_layers(below, above);
        return None;
    };
    style.elements = join_layers(below, above);
    Some(selected)
}

fn send_element_to_bottom(style: &mut Style, index: usize) -> Option<usize> {
    if index >= style.elements.len() {
        return None;
    }
    let (below, above, in_above, position) = locate_element(&style.elements, index);
    let (mut below, mut above) = (below, above);
    let removed = if in_above {
        above.remove(position)
    } else {
        below.remove(position)
    };
    let mut removed = removed;
    removed.above_content = false;
    below.insert(0, removed);
    style.elements = join_layers(below, above);
    Some(0)
}

fn send_element_to_top(style: &mut Style, index: usize) -> Option<usize> {
    if index >= style.elements.len() {
        return None;
    }
    let (below, above, in_above, position) = locate_element(&style.elements, index);
    let (mut below, mut above) = (below, above);
    let removed = if in_above {
        above.remove(position)
    } else {
        below.remove(position)
    };
    let mut removed = removed;
    removed.above_content = true;
    above.push(removed);
    let selected = below.len() + above.len() - 1;
    style.elements = join_layers(below, above);
    Some(selected)
}

fn set_element_layer(style: &mut Style, index: usize, above_content: bool) -> Option<usize> {
    if index >= style.elements.len() {
        return None;
    }
    let (below, above, in_above, position) = locate_element(&style.elements, index);
    let (mut below, mut above) = (below, above);
    let mut removed = if in_above {
        above.remove(position)
    } else {
        below.remove(position)
    };
    removed.above_content = above_content;
    let selected = if above_content {
        above.insert(0, removed);
        below.len()
    } else {
        let selected = below.len();
        below.push(removed);
        selected
    };
    style.elements = join_layers(below, above);
    Some(selected)
}

fn hex_to_rgba(color: u32) -> gdk::RGBA {
    gdk::RGBA::new(
        f64::from((color >> 16) & 255) as f32 / 255.,
        f64::from((color >> 8) & 255) as f32 / 255.,
        f64::from(color & 255) as f32 / 255.,
        1.,
    )
}

fn color_to_hex(color: &gdk::RGBA) -> u32 {
    ((color.red() * 255.).round().clamp(0., 255.) as u32) << 16
        | ((color.green() * 255.).round().clamp(0., 255.) as u32) << 8
        | (color.blue() * 255.).round().clamp(0., 255.) as u32
}

fn color_row(title: &str, color: u32) -> (adw::ActionRow, gtk::ColorDialogButton) {
    let dialog = gtk::ColorDialog::new();
    dialog.set_with_alpha(false);
    let button = gtk::ColorDialogButton::new(Some(dialog));
    button.set_rgba(&hex_to_rgba(color));
    button.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable_widget(&button)
        .build();
    row.add_suffix(&button);
    (row, button)
}

fn image_row(title: &str) -> (adw::ActionRow, gtk::Button, gtk::Button) {
    let choose = super::icon("document-open-symbolic", "Escolher imagem");
    choose.add_css_class("flat");
    let remove = super::icon("list-remove-symbolic", "Remover imagem");
    remove.add_css_class("flat");
    remove.set_sensitive(false);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    actions.append(&choose);
    actions.append(&remove);
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle("Nenhuma imagem")
        .build();
    row.add_suffix(&actions);
    (row, choose, remove)
}

fn choose_image<F: Fn() + 'static, G: Fn() + 'static>(
    window: &glib::WeakRef<gtk::Window>,
    style: Rc<RefCell<Style>>,
    updating: Rc<Cell<bool>>,
    sync_controls: Rc<F>,
    apply_style: Rc<G>,
    page: bool,
) {
    let Some(window) = window.upgrade() else {
        return;
    };
    let dialog = gtk::FileDialog::builder().title("Escolher imagem").build();
    let window_clone = window.clone();
    dialog.open(Some(&window), gio::Cancellable::NONE, move |out| {
        if let Ok(file) = out
            && let Some(path) = file.path()
        {
            match load_image_asset(&path) {
                Ok(asset) => {
                    let asset = Arc::new(asset);
                    if page {
                        style.borrow_mut().page_image = Some(asset);
                    } else {
                        style.borrow_mut().card_image = Some(asset);
                    }
                    updating.set(false);
                    sync_controls();
                    apply_style();
                }
                Err(error) => notice(
                    window_clone.upcast_ref::<gtk::Window>(),
                    "Não foi possível abrir a imagem",
                    &error,
                ),
            }
        }
    });
}

fn load_image_asset(path: &Path) -> Result<ImageAsset, String> {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
    {
        return crate::library_export::load_svg_image(path);
    }
    let pixbuf = gdk_pixbuf::Pixbuf::from_file(path).map_err(|error| error.to_string())?;
    let width = pixbuf.width() as u32;
    let height = pixbuf.height() as u32;
    if width == 0 || height == 0 {
        return Err("Imagem vazia.".into());
    }
    let channels = pixbuf.n_channels() as usize;
    let stride = pixbuf.rowstride() as usize;
    let bytes = pixbuf.read_pixel_bytes();
    let data = bytes.as_ref();
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        let row = &data[y * stride..y * stride + width as usize * channels];
        for x in 0..width as usize {
            let pixel = &row[x * channels..x * channels + channels];
            match channels {
                1 => rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], 255]),
                2 => rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]),
                3 => rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]),
                _ => rgba.extend_from_slice(&pixel[..4]),
            }
        }
    }
    Ok(ImageAsset {
        width,
        height,
        rgba: Arc::new(rgba),
    })
}

fn parse_price(text: &str) -> Result<Option<f64>, ()> {
    let raw = text.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let raw = raw.strip_prefix("R$").unwrap_or(raw).trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let normalized = if raw.contains(',') {
        raw.replace('.', "").replace(',', ".")
    } else {
        raw.to_owned()
    };
    let value = normalized.parse::<f64>().map_err(|_| ())?;
    if !value.is_finite() || value < 0. {
        return Err(());
    }
    Ok(Some(value))
}

fn slug(title: &str) -> String {
    let mut slug = String::new();
    for character in title.trim().chars() {
        if character.is_alphanumeric() {
            slug.extend(character.to_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "biblioteca".into()
    } else {
        slug.to_owned()
    }
}

fn notice(window: &gtk::Window, title: &str, body: &str) {
    let dialog = adw::AlertDialog::new(Some(title), Some(body));
    dialog.add_response("close", "Fechar");
    dialog.present(Some(window));
}

#[derive(Default)]
struct Progress {
    cancel: AtomicBool,
    done: AtomicBool,
    current: AtomicUsize,
    total: AtomicUsize,
}

fn run(
    window: &gtk::Window,
    document: Arc<Document>,
    folder: PathBuf,
    name: String,
    format: OutputFormat,
    layout: Layout,
) {
    let dialog = adw::AlertDialog::new(Some("Exportando catálogo"), None);
    let status = label("Preparando catálogo…", "");
    dialog.set_extra_child(Some(&status));
    dialog.add_response("cancel", "Cancelar");
    dialog.set_close_response("cancel");
    let progress = Arc::new(Progress::default());
    let cancel = progress.clone();
    dialog.connect_response(Some("cancel"), move |_, _| {
        cancel.cancel.store(true, Ordering::Relaxed);
    });
    dialog.present(Some(window));
    let display = progress.clone();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        if display.done.load(Ordering::Relaxed) || display.cancel.load(Ordering::Relaxed) {
            return glib::ControlFlow::Break;
        }
        let total = display.total.load(Ordering::Relaxed);
        if total > 0 {
            let current = display.current.load(Ordering::Relaxed).min(total);
            status.set_text(&format!("{current} de {total} matrizes renderizadas"));
        }
        glib::ControlFlow::Continue
    });
    let worker = progress.clone();
    let window = window.clone();
    work(
        move || -> Outcome<_> {
            result(export(
                &document,
                &folder,
                &name,
                format,
                layout,
                |current, total| {
                    worker.total.store(total, Ordering::Relaxed);
                    worker.current.store(current, Ordering::Relaxed);
                    !worker.cancel.load(Ordering::Relaxed)
                },
            ))
        },
        move |out| {
            progress.done.store(true, Ordering::Relaxed);
            let cancelled = progress.cancel.load(Ordering::Relaxed);
            dialog.force_close();
            match out {
                Ok(path) => notice(&window, "Catálogo exportado", &path.to_string_lossy()),
                Err(e) if !cancelled => notice(&window, "Não foi possível exportar", &e),
                Err(_) => {}
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_keeps_readable_names_and_has_a_fallback() {
        assert_eq!(slug("Coleção de inverno"), "coleção-de-inverno");
        assert_eq!(slug("  Bordados / 2026  "), "bordados-2026");
        assert_eq!(slug("***"), "biblioteca");
    }

    #[test]
    fn price_parser_accepts_brazilian_and_plain_decimal_forms() {
        assert_eq!(parse_price(""), Ok(None));
        assert_eq!(parse_price("35"), Ok(Some(35.)));
        assert_eq!(parse_price("35,5"), Ok(Some(35.5)));
        assert_eq!(parse_price("R$ 1.234,56"), Ok(Some(1234.56)));
        assert_eq!(parse_price("35.50"), Ok(Some(35.5)));
        assert!(parse_price("-2").is_err());
        assert!(parse_price("abc").is_err());
    }

    #[test]
    fn layer_reordering_crosses_content_boundary_and_sends_to_edges() {
        let mut style = Style {
            elements: vec![
                DecorElement::new(DecorKind::Star, 10., 10., 20., 1, 1., false),
                DecorElement::new(DecorKind::Heart, 20., 20., 20., 2, 1., false),
                DecorElement::new(DecorKind::Moon, 30., 30., 20., 3, 1., true),
            ],
            ..Style::default()
        };
        let next = move_element_up(&mut style, 1).unwrap();
        assert_eq!(next, 1);
        assert!(style.elements[1].above_content);
        assert_eq!(style.elements[1].kind, DecorKind::Heart);
        let next = move_element_down(&mut style, 1).unwrap();
        assert_eq!(next, 1);
        assert!(!style.elements[1].above_content);
        let next = send_element_to_bottom(&mut style, 1).unwrap();
        assert_eq!(next, 0);
        assert_eq!(style.elements[0].kind, DecorKind::Heart);
        assert!(!style.elements[0].above_content);
        let next = send_element_to_top(&mut style, 0).unwrap();
        assert_eq!(next, style.elements.len() - 1);
        assert!(style.elements[next].above_content);
        assert_eq!(style.elements[next].kind, DecorKind::Heart);
        let next = set_element_layer(&mut style, next, false).unwrap();
        assert!(!style.elements[next].above_content);
        assert_eq!(style.elements[next].kind, DecorKind::Heart);
    }
}
