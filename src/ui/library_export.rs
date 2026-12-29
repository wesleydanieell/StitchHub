use super::{Outcome, label, result, work};
use crate::{
    library::{Entry, Library},
    library_export::{
        CardSize, CatalogFields, CatalogMode, DetailKind, Document, ImageAsset, Layout,
        MeasureUnit, OutputFormat, Preset, Style, TemplateField, export, page_size,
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
    body.append(&pane);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));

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
    let catalog_page = sidebar_page();
    let pricing_page = sidebar_page();
    let fields_page = sidebar_page();
    let text_page = sidebar_page();
    let appearance_page = sidebar_page();
    let group = adw::PreferencesGroup::builder()
        .title("Estrutura do catálogo")
        .description("Defina modo, formato, layout e arquivo de saída.")
        .build();
    let title_row = adw::EntryRow::builder()
        .title("Título do catálogo")
        .text(document.title())
        .build();
    let description_row = adw::EntryRow::builder()
        .title("Descrição (texto abaixo do título)")
        .text(document.description())
        .build();
    let text_content_group = adw::PreferencesGroup::builder()
        .title("Título e descrição")
        .description("A descrição substitui o subtítulo automático abaixo do título; se vazia, exibe o resumo do catálogo.")
        .build();
    text_content_group.add(&title_row);
    text_content_group.add(&description_row);
    text_page.append(&text_content_group);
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
    catalog_page.append(&group);

    let pricing_group = adw::PreferencesGroup::builder()
        .title("Preços")
        .description("O valor de cada matriz é calculado pelos pontos e ajustado pelos limites e arredondamento.")
        .build();
    let price_row = adw::EntryRow::builder()
        .title("Valor por mil pontos (R$)")
        .build();
    pricing_group.add(&price_row);
    let auto_price_row = adw::SwitchRow::builder()
        .title("Calcular milheiro automaticamente")
        .subtitle("Usa mínimo, máximo e os pontos das matrizes ativas")
        .build();
    pricing_group.add(&auto_price_row);
    let min_price_row = adw::EntryRow::builder().title("Preço mínimo (R$)").build();
    pricing_group.add(&min_price_row);
    let max_price_row = adw::EntryRow::builder().title("Preço máximo (R$)").build();
    pricing_group.add(&max_price_row);
    let round_price_row = adw::SwitchRow::builder()
        .title("Arredondar preço")
        .subtitle("Arredonda cada valor para o real mais próximo")
        .build();
    pricing_group.add(&round_price_row);
    let average_price_row = adw::SwitchRow::builder()
        .title("Mostrar preço médio")
        .subtitle("Exibe a média dos valores das matrizes ativas no catálogo")
        .build();
    pricing_group.add(&average_price_row);
    pricing_page.append(&pricing_group);
    let price_summary = label("", "dim-label");
    price_summary.set_wrap(true);
    price_summary.set_halign(gtk::Align::Start);
    price_summary.set_margin_start(6);
    price_summary.set_margin_end(6);
    pricing_page.append(&price_summary);

    let templates = document.templates();
    let price_template_group = adw::PreferencesGroup::builder()
        .title("Label do valor")
        .description("Tokens: {price}, {stitches}, {dimensions}, {colors}, {time}, {title}, {extension}, {width}, {height}. Tokens vazios ou desconhecidos são omitidos.")
        .build();
    let price_template_row = adw::EntryRow::builder()
        .title("Modelo price_label_template")
        .text(templates.price.as_str())
        .build();
    price_template_group.add(&price_template_row);
    pricing_page.append(&price_template_group);
    let price_template_preview = label("", "dim-label");
    price_template_preview.set_wrap(true);
    price_template_preview.set_halign(gtk::Align::Start);
    price_template_preview.set_margin_start(6);
    price_template_preview.set_margin_end(6);
    pricing_page.append(&price_template_preview);

    let fields_group = adw::PreferencesGroup::builder()
        .title("Informações exibidas")
        .description(
            "Ative cada informação e use o botão de ajustes para cor, tamanho e modelo do texto.",
        )
        .build();
    let dimensions_switch = adw::SwitchRow::builder()
        .title("Tamanho")
        .subtitle("Dimensões da matriz")
        .build();
    let colors_switch = adw::SwitchRow::builder()
        .title("Quantidade de cores")
        .build();
    let stitches_switch = adw::SwitchRow::builder()
        .title("Quantidade de pontos")
        .build();
    let time_switch = adw::SwitchRow::builder().title("Tempo estimado").build();
    let extension_switch = adw::SwitchRow::builder()
        .title("Extensão do arquivo")
        .subtitle("Exibe .pes, .jef etc. no final do nome da matriz")
        .build();
    let value_switch = adw::SwitchRow::builder()
        .title("Valor")
        .subtitle("Preço calculado de cada matriz")
        .build();
    for row in [
        &dimensions_switch,
        &colors_switch,
        &stitches_switch,
        &time_switch,
        &extension_switch,
        &value_switch,
    ] {
        fields_group.add(row);
    }
    fields_page.append(&fields_group);

    let size_group = adw::PreferencesGroup::builder()
        .title("Tamanho")
        .description("Unidade e arredondamento das dimensões exibidas.")
        .build();
    let unit = gtk::DropDown::from_strings(&["Milímetros (mm)", "Centímetros (cm)"]);
    unit.set_valign(gtk::Align::Center);
    let unit_row = adw::ActionRow::builder()
        .title("Unidade de medida")
        .activatable_widget(&unit)
        .build();
    unit_row.add_suffix(&unit);
    size_group.add(&unit_row);
    let round_size_row = adw::SwitchRow::builder()
        .title("Arredondar tamanho")
        .subtitle("Sem casas decimais na unidade selecionada")
        .build();
    size_group.add(&round_size_row);
    fields_page.append(&size_group);

    let style = Rc::new(RefCell::new(document.style()));
    let updating = Rc::new(Cell::new(false));

    let header_group = adw::PreferencesGroup::builder()
        .title("Cabeçalho do catálogo")
        .description("Tamanho e cor do título e da descrição no topo das páginas.")
        .build();
    let (header_title_size_row, header_title_size) = spin_row(
        "Tamanho do título",
        12.,
        32.,
        0.5,
        style.borrow().header_title_size,
    );
    header_group.add(&header_title_size_row);
    let (header_title_color_row, header_title_color) =
        color_row("Cor do título", style.borrow().header_title_color);
    header_group.add(&header_title_color_row);
    let (header_description_size_row, header_description_size) = spin_row(
        "Tamanho da descrição",
        7.,
        20.,
        0.5,
        style.borrow().header_description_size,
    );
    header_group.add(&header_description_size_row);
    let (header_description_color_row, header_description_color) =
        color_row("Cor da descrição", style.borrow().header_description_color);
    header_group.add(&header_description_color_row);
    text_page.append(&header_group);

    let card_labels_group = adw::PreferencesGroup::builder()
        .title("Labels dos cards")
        .description("Tamanho e cor dos textos dentro dos cards de matrizes.")
        .build();
    let (card_title_size_row, card_title_size) = spin_row(
        "Tamanho do título do card",
        7.,
        20.,
        0.5,
        style.borrow().card_title_size,
    );
    card_labels_group.add(&card_title_size_row);
    let (card_title_color_row, card_title_color) =
        color_row("Cor do título do card", style.borrow().card_title_color);
    card_labels_group.add(&card_title_color_row);
    let (card_detail_size_row, card_detail_size) = spin_row(
        "Tamanho dos detalhes do card",
        5.5,
        14.,
        0.5,
        style.borrow().card_detail_size,
    );
    card_labels_group.add(&card_detail_size_row);
    text_page.append(&card_labels_group);

    let card_description_group = adw::PreferencesGroup::builder()
        .title("Descrição geral dos cards")
        .description("Linha extra abaixo de cada matriz usando os mesmos tokens do label do valor.")
        .build();
    let card_description_row = adw::EntryRow::builder()
        .title("Modelo da descrição dos cards")
        .text(templates.card_description.as_str())
        .build();
    card_description_group.add(&card_description_row);
    let card_description_preview = label("", "dim-label");
    card_description_preview.set_wrap(true);
    card_description_preview.set_halign(gtk::Align::Start);
    card_description_preview.set_margin_start(6);
    card_description_preview.set_margin_end(6);
    text_page.append(&card_description_group);
    text_page.append(&card_description_preview);

    let detail_specs = [
        (
            DetailKind::Dimensions,
            TemplateField::Dimensions,
            "Tamanho",
            "{dimensions}",
            dimensions_switch.clone(),
            18.,
        ),
        (
            DetailKind::Colors,
            TemplateField::Colors,
            "Quantidade de cores",
            "{colors} cores",
            colors_switch.clone(),
            18.,
        ),
        (
            DetailKind::Stitches,
            TemplateField::Stitches,
            "Quantidade de pontos",
            "{stitches} pontos",
            stitches_switch.clone(),
            18.,
        ),
        (
            DetailKind::Time,
            TemplateField::Time,
            "Tempo estimado",
            "Tempo est.: ~{time}",
            time_switch.clone(),
            18.,
        ),
        (
            DetailKind::Extension,
            TemplateField::Extension,
            "Extensão do arquivo",
            ".{extension}",
            extension_switch.clone(),
            26.,
        ),
        (
            DetailKind::Value,
            TemplateField::Price,
            "Valor",
            "Valor: {price}",
            value_switch.clone(),
            18.,
        ),
    ];
    let detail_controls = Rc::new(
        detail_specs
            .into_iter()
            .map(
                |(kind, template_field, title, template_hint, row, max_size)| {
                    let controls = detail_controls(
                        kind,
                        template_field,
                        title,
                        template_hint,
                        style.borrow().detail_color(kind),
                        style.borrow().detail_size(kind),
                        max_size,
                        templates.get(template_field),
                    );
                    row.add_suffix(&controls.button);
                    controls
                },
            )
            .collect::<Vec<_>>(),
    );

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
        .title("Estilo do catálogo")
        .subtitle("Cores, fontes e decorações prontas")
        .activatable_widget(&preset)
        .build();
    preset_row.add_suffix(&preset);
    preset_group.add(&preset_row);
    appearance_page.append(&preset_group);

    let background_group = adw::PreferencesGroup::builder()
        .title("Fundo personalizado")
        .build();
    let (page_color_row, page_color) = color_row("Cor de fundo", style.borrow().page_background);
    background_group.add(&page_color_row);
    let (page_image_row, page_image_choose, page_image_remove) = image_row("Imagem de fundo");
    background_group.add(&page_image_row);
    let (card_color_row, card_color) = color_row("Fundo dos cards", style.borrow().card_background);
    background_group.add(&card_color_row);
    let (card_image_row, card_image_choose, card_image_remove) = image_row("Imagem dos cards");
    background_group.add(&card_image_row);
    appearance_page.append(&background_group);

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(120);
    stack.set_vexpand(true);
    stack.set_hhomogeneous(true);
    stack.set_vhomogeneous(false);
    for (name, title, page) in [
        ("catalog", "Catálogo", &catalog_page),
        ("pricing", "Preços", &pricing_page),
        ("fields", "Exibição", &fields_page),
        ("text", "Textos", &text_page),
        ("appearance", "Aparência", &appearance_page),
    ] {
        stack.add_titled(&sidebar_scroll(page), Some(name), title);
    }
    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(&stack));
    switcher.set_hexpand(true);
    switcher.set_halign(gtk::Align::Fill);
    let side = gtk::Box::new(gtk::Orientation::Vertical, 8);
    side.set_margin_top(12);
    side.set_margin_bottom(10);
    side.set_margin_start(10);
    side.set_margin_end(10);
    side.set_width_request(370);
    side.append(&switcher);
    side.append(&stack);
    side.append(&description);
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
    let preview_page = Rc::new(Cell::new(0usize));
    let preview_layout = Rc::new(Cell::new(default_layout));
    let texture_cache = Rc::new(RefCell::new(
        HashMap::<(u64, Layout, usize), gdk::Texture>::new(),
    ));
    {
        let (document, selected_items, anchor, preview_page, preview_layout) = (
            document.clone(),
            selected_items.clone(),
            anchor.clone(),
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
    let price_auto_active = Rc::new(Cell::new(false));
    let sync_controls = {
        let document = document.clone();
        let style = style.clone();
        let updating = updating.clone();
        let page_color = page_color.clone();
        let card_color = card_color.clone();
        let header_title_color = header_title_color.clone();
        let header_title_size = header_title_size.clone();
        let detail_controls = detail_controls.clone();
        let price_template_row = price_template_row.clone();
        let price_template_preview = price_template_preview.clone();
        let card_description_row = card_description_row.clone();
        let card_description_preview = card_description_preview.clone();
        let header_description_color = header_description_color.clone();
        let header_description_size = header_description_size.clone();
        let card_title_color = card_title_color.clone();
        let card_title_size = card_title_size.clone();
        let card_detail_size = card_detail_size.clone();
        let mode = mode.clone();
        let unit = unit.clone();
        let price_row = price_row.clone();
        let price_summary = price_summary.clone();
        let price_auto_active = price_auto_active.clone();
        let auto_price_row = auto_price_row.clone();
        let round_price_row = round_price_row.clone();
        let average_price_row = average_price_row.clone();
        let dimensions_switch = dimensions_switch.clone();
        let colors_switch = colors_switch.clone();
        let stitches_switch = stitches_switch.clone();
        let time_switch = time_switch.clone();
        let extension_switch = extension_switch.clone();
        let value_switch = value_switch.clone();
        let round_size_row = round_size_row.clone();
        let page_image_row = page_image_row.clone();
        let page_image_remove = page_image_remove.clone();
        let card_image_row = card_image_row.clone();
        let card_image_remove = card_image_remove.clone();
        Rc::new(move || {
            updating.set(true);
            let current = style.borrow().clone();
            let options = document.options();
            let fields = options.fields;
            page_color.set_rgba(&hex_to_rgba(current.page_background));
            card_color.set_rgba(&hex_to_rgba(current.card_background));
            header_title_color.set_rgba(&hex_to_rgba(current.header_title_color));
            header_title_size.set_value(current.header_title_size);
            header_description_color.set_rgba(&hex_to_rgba(current.header_description_color));
            header_description_size.set_value(current.header_description_size);
            card_title_color.set_rgba(&hex_to_rgba(current.card_title_color));
            card_title_size.set_value(current.card_title_size);
            card_detail_size.set_value(current.card_detail_size);
            let templates = document.templates();
            for controls in detail_controls.iter() {
                controls
                    .color
                    .set_rgba(&hex_to_rgba(current.detail_color(controls.kind)));
                controls.size.set_value(current.detail_size(controls.kind));
                let template = templates.get(controls.template_field);
                if controls.template.text().as_str() != template {
                    controls.template.set_text(template);
                }
                let preview = document.preview_template(template);
                controls.preview.set_text(&format!(
                    "Prévia: {}",
                    if preview.is_empty() { "—" } else { &preview }
                ));
            }
            let price_template = templates.get(TemplateField::Price);
            if price_template_row.text().as_str() != price_template {
                price_template_row.set_text(price_template);
            }
            let price_preview = document.preview_template(price_template);
            price_template_preview.set_text(&format!(
                "Prévia: {}",
                if price_preview.is_empty() {
                    "—"
                } else {
                    &price_preview
                }
            ));
            let card_description = templates.get(TemplateField::CardDescription);
            if card_description_row.text().as_str() != card_description {
                card_description_row.set_text(card_description);
            }
            let description_preview = document.preview_template(card_description);
            card_description_preview.set_text(&format!(
                "Prévia: {}",
                if description_preview.is_empty() {
                    "—"
                } else {
                    &description_preview
                }
            ));
            mode.set_selected(match current.mode {
                CatalogMode::Client => 0,
                CatalogMode::Internal => 1,
            });
            unit.set_selected(match options.unit {
                MeasureUnit::Millimeters => 0,
                MeasureUnit::Centimeters => 1,
            });
            auto_price_row.set_active(options.auto_price_per_thousand);
            let was_auto = price_auto_active.replace(options.auto_price_per_thousand);
            if options.auto_price_per_thousand {
                let computed = document
                    .effective_price_per_thousand()
                    .map(format_price_input)
                    .unwrap_or_default();
                if price_row.text().as_str() != computed {
                    price_row.set_text(&computed);
                }
                price_row.remove_css_class("error");
                price_row.set_editable(false);
            } else {
                price_row.set_editable(true);
                if was_auto {
                    let manual = document
                        .price_per_thousand()
                        .map(format_price_input)
                        .unwrap_or_default();
                    price_row.set_text(&manual);
                }
            }
            let summary = if options.auto_price_per_thousand {
                match document.effective_price_per_thousand() {
                    Some(rate) => format!(
                        "Milheiro calculado: R$ {} por mil pontos.",
                        format_price_input(rate)
                    ),
                    None => "Informe preço mínimo e máximo e tenha matrizes ativas com pontos diferentes para calcular o milheiro.".into(),
                }
            } else {
                match document.price_per_thousand() {
                    Some(rate) => format!(
                        "Milheiro manual: R$ {} por mil pontos.",
                        format_price_input(rate)
                    ),
                    None => "Informe o valor por mil pontos ou ative o cálculo automático.".into(),
                }
            };
            price_summary.set_text(&summary);
            round_price_row.set_active(options.round_price);
            average_price_row.set_active(options.show_average_price);
            dimensions_switch.set_active(fields.dimensions);
            colors_switch.set_active(fields.colors);
            stitches_switch.set_active(fields.stitches);
            time_switch.set_active(fields.estimated_time);
            extension_switch.set_active(fields.extension);
            value_switch.set_active(fields.value);
            round_size_row.set_active(options.round_size);
            page_image_row.set_subtitle(if current.page_image.is_some() {
                "Imagem selecionada · PNG, JPG ou SVG"
            } else {
                "Nenhuma imagem"
            });
            card_image_row.set_subtitle(if current.card_image.is_some() {
                "Imagem selecionada · PNG, JPG ou SVG"
            } else {
                "Nenhuma imagem"
            });
            page_image_remove.set_sensitive(current.page_image.is_some());
            card_image_remove.set_sensitive(current.card_image.is_some());
            updating.set(false);
        })
    };

    {
        let (document, sync_controls, sync, refresh_base) = (
            document.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        include_all.connect_clicked(move |_| {
            document.set_all_included(true);
            sync_controls();
            sync();
            refresh_base();
        });
    }
    {
        let (document, sync_controls, sync, refresh_base) = (
            document.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        exclude_all.connect_clicked(move |_| {
            document.set_all_included(false);
            sync_controls();
            sync();
            refresh_base();
        });
    }
    {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(1);
        let (document, selected_layout, area_weak, index, anchor, selected_items, sync) = (
            document.clone(),
            selected_layout.clone(),
            overlay_area.downgrade(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync.clone(),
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
        let (
            document,
            selected_layout,
            area_weak,
            index,
            anchor,
            selected_items,
            sync_controls,
            sync,
            refresh_base,
        ) = (
            document.clone(),
            selected_layout.clone(),
            overlay_area.downgrade(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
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
            let (include_doc, include_controls, include_sync, include_refresh) = (
                document.clone(),
                sync_controls.clone(),
                sync.clone(),
                refresh_base.clone(),
            );
            super::file_actions::menu_item(
                &menu,
                &pop,
                "list-add-symbolic",
                &include_label,
                move || {
                    for &index in &targets_include {
                        include_doc.set_included(index, true);
                    }
                    include_controls();
                    include_sync();
                    include_refresh();
                },
            );
            let exclude_label = if targets.len() > 1 {
                format!("Excluir seleção ({})", targets.len())
            } else {
                "Excluir do catálogo".into()
            };
            let targets_exclude = targets.clone();
            let (exclude_doc, exclude_controls, exclude_sync, exclude_refresh) = (
                document.clone(),
                sync_controls.clone(),
                sync.clone(),
                refresh_base.clone(),
            );
            super::file_actions::menu_item(
                &menu,
                &pop,
                "list-remove-symbolic",
                &exclude_label,
                move || {
                    for &index in &targets_exclude {
                        exclude_doc.set_included(index, false);
                    }
                    exclude_controls();
                    exclude_sync();
                    exclude_refresh();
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
        let (document, updating, sync_controls, sync, refresh_base) = (
            document.clone(),
            updating.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        price_row.connect_changed(move |row| {
            if updating.get() {
                return;
            }
            match parse_price(row.text().as_str()) {
                Ok(price) => {
                    row.remove_css_class("error");
                    document.set_price_per_thousand(price);
                    sync_controls();
                    sync();
                    refresh_base();
                }
                Err(()) => row.add_css_class("error"),
            }
        });
    }
    {
        let (document, sync_controls, sync, refresh_base) = (
            document.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        let min_row = min_price_row.clone();
        let max_row = max_price_row.clone();
        let apply_bounds = Rc::new(move || {
            let min = parse_price(min_row.text().as_str());
            let max = parse_price(max_row.text().as_str());
            let range_valid = match (&min, &max) {
                (Ok(Some(min)), Ok(Some(max))) => min <= max,
                _ => true,
            };
            if min.is_ok() && range_valid {
                min_row.remove_css_class("error");
            } else {
                min_row.add_css_class("error");
            }
            if max.is_ok() && range_valid {
                max_row.remove_css_class("error");
            } else {
                max_row.add_css_class("error");
            }
            if let (Ok(min), Ok(max)) = (min, max)
                && range_valid
            {
                document.set_price_range(min, max);
                sync_controls();
                sync();
                refresh_base();
            }
        });
        let apply_min = apply_bounds.clone();
        min_price_row.connect_changed(move |_| apply_min());
        max_price_row.connect_changed(move |_| apply_bounds());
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
        let (document, sync, refresh_base) = (document.clone(), sync.clone(), refresh_base.clone());
        description_row.connect_changed(move |row| {
            document.set_description(row.text().as_str());
            sync();
            refresh_base();
        });
    }
    for (button, apply) in [
        (
            &header_title_color,
            (|style: &mut Style, color| style.header_title_color = color) as fn(&mut Style, u32),
        ),
        (&header_description_color, |style: &mut Style, color| {
            style.header_description_color = color
        }),
        (&card_title_color, |style: &mut Style, color| {
            style.card_title_color = color
        }),
    ] {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        button.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            apply(&mut style.borrow_mut(), color_to_hex(&button.rgba()));
            apply_style();
        });
    }
    for (spin, apply) in [
        (
            &header_title_size,
            (|style: &mut Style, size| style.header_title_size = size) as fn(&mut Style, f64),
        ),
        (&header_description_size, |style: &mut Style, size| {
            style.header_description_size = size
        }),
        (&card_title_size, |style: &mut Style, size| {
            style.card_title_size = size
        }),
        (&card_detail_size, |style: &mut Style, size| {
            style.card_detail_size = size
        }),
    ] {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        spin.connect_value_changed(move |spin| {
            if updating.get() {
                return;
            }
            apply(&mut style.borrow_mut(), spin.value());
            apply_style();
        });
    }
    for controls in detail_controls.iter() {
        {
            let (style, updating, apply_style) =
                (style.clone(), updating.clone(), apply_style.clone());
            let kind = controls.kind;
            controls.color.connect_rgba_notify(move |button| {
                if updating.get() {
                    return;
                }
                style
                    .borrow_mut()
                    .set_detail_color(kind, color_to_hex(&button.rgba()));
                apply_style();
            });
        }
        {
            let (style, updating, apply_style) =
                (style.clone(), updating.clone(), apply_style.clone());
            let kind = controls.kind;
            controls.size.connect_value_changed(move |spin| {
                if updating.get() {
                    return;
                }
                style.borrow_mut().set_detail_size(kind, spin.value());
                apply_style();
            });
        }
        {
            let (document, updating, sync_controls, sync, refresh_base) = (
                document.clone(),
                updating.clone(),
                sync_controls.clone(),
                sync.clone(),
                refresh_base.clone(),
            );
            let field = controls.template_field;
            let preview = controls.preview.clone();
            controls.template.connect_changed(move |entry| {
                if updating.get() {
                    return;
                }
                let template = entry.text().to_string();
                document.set_template(field, &template);
                let rendered = document.preview_template(&template);
                preview.set_text(&format!(
                    "Prévia: {}",
                    if rendered.is_empty() {
                        "—"
                    } else {
                        &rendered
                    }
                ));
                sync_controls();
                sync();
                refresh_base();
            });
        }
    }
    {
        let (document, updating, sync_controls, sync, refresh_base) = (
            document.clone(),
            updating.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        let preview = price_template_preview.clone();
        price_template_row.connect_changed(move |row| {
            if updating.get() {
                return;
            }
            let template = row.text().to_string();
            document.set_template(TemplateField::Price, &template);
            let rendered = document.preview_template(&template);
            preview.set_text(&format!(
                "Prévia: {}",
                if rendered.is_empty() {
                    "—"
                } else {
                    &rendered
                }
            ));
            sync_controls();
            sync();
            refresh_base();
        });
    }
    {
        let (document, updating, sync_controls, sync, refresh_base) = (
            document.clone(),
            updating.clone(),
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        let preview = card_description_preview.clone();
        card_description_row.connect_changed(move |row| {
            if updating.get() {
                return;
            }
            let template = row.text().to_string();
            document.set_template(TemplateField::CardDescription, &template);
            let rendered = document.preview_template(&template);
            preview.set_text(&format!(
                "Prévia: {}",
                if rendered.is_empty() {
                    "—"
                } else {
                    &rendered
                }
            ));
            sync_controls();
            sync();
            refresh_base();
        });
    }
    bind_switch(
        &auto_price_row,
        updating.clone(),
        {
            let document = document.clone();
            move |active| document.set_auto_price_per_thousand(active)
        },
        sync_controls.clone(),
        sync.clone(),
        refresh_base.clone(),
    );
    bind_switch(
        &round_price_row,
        updating.clone(),
        {
            let document = document.clone();
            move |active| document.set_round_price(active)
        },
        sync_controls.clone(),
        sync.clone(),
        refresh_base.clone(),
    );
    bind_switch(
        &average_price_row,
        updating.clone(),
        {
            let document = document.clone();
            move |active| document.set_show_average_price(active)
        },
        sync_controls.clone(),
        sync.clone(),
        refresh_base.clone(),
    );
    bind_switch(
        &round_size_row,
        updating.clone(),
        {
            let document = document.clone();
            move |active| document.set_round_size(active)
        },
        sync_controls.clone(),
        sync.clone(),
        refresh_base.clone(),
    );
    for (row, apply) in [
        (
            &dimensions_switch,
            (|fields: &mut CatalogFields, active| fields.dimensions = active)
                as fn(&mut CatalogFields, bool),
        ),
        (&colors_switch, |fields: &mut CatalogFields, active| {
            fields.colors = active
        }),
        (&stitches_switch, |fields: &mut CatalogFields, active| {
            fields.stitches = active
        }),
        (&time_switch, |fields: &mut CatalogFields, active| {
            fields.estimated_time = active
        }),
        (&extension_switch, |fields: &mut CatalogFields, active| {
            fields.extension = active
        }),
        (&value_switch, |fields: &mut CatalogFields, active| {
            fields.value = active
        }),
    ] {
        bind_field_switch(
            row,
            updating.clone(),
            document.clone(),
            apply,
            sync_controls.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
    }
    {
        let (document, updating, sync, refresh_base) = (
            document.clone(),
            updating.clone(),
            sync.clone(),
            refresh_base.clone(),
        );
        unit.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            document.set_unit(if dropdown.selected() == 1 {
                MeasureUnit::Centimeters
            } else {
                MeasureUnit::Millimeters
            });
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
        let (style, updating, apply_style, sync_controls) = (
            style.clone(),
            updating.clone(),
            apply_style.clone(),
            sync_controls.clone(),
        );
        mode.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            style.borrow_mut().mode = match dropdown.selected() {
                0 => CatalogMode::Client,
                _ => CatalogMode::Internal,
            };
            apply_style();
            sync_controls();
        });
    }
    {
        let (style, updating, sync_controls, apply_style) = (
            style.clone(),
            updating.clone(),
            sync_controls.clone(),
            apply_style.clone(),
        );
        preset.connect_selected_notify(move |dropdown| {
            if updating.get() {
                return;
            }
            let Some(preset) = Preset::ALL.get(dropdown.selected() as usize).copied() else {
                return;
            };
            let mode = style.borrow().mode;
            *style.borrow_mut() = preset.style(mode);
            sync_controls();
            apply_style();
        });
    }
    {
        let (style, updating, apply_style) = (style.clone(), updating.clone(), apply_style.clone());
        page_color.connect_rgba_notify(move |button| {
            if updating.get() {
                return;
            }
            let mut current = style.borrow_mut();
            current.page_background = color_to_hex(&button.rgba());
            current.page_gradient = None;
            drop(current);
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
        let (style, sync_controls, apply_style) =
            (style.clone(), sync_controls.clone(), apply_style.clone());
        page_image_remove.connect_clicked(move |_| {
            style.borrow_mut().page_image = None;
            sync_controls();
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
    sync();
    redraw_base();
    let weak = window.downgrade();
    save.connect_clicked(move |_| {
        let (Some(window), Some(layout)) = (weak.upgrade(), selected_layout()) else {
            return;
        };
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

fn bind_switch<S, F, G>(
    row: &adw::SwitchRow,
    updating: Rc<Cell<bool>>,
    apply: impl Fn(bool) + 'static,
    sync_controls: Rc<S>,
    sync: Rc<F>,
    refresh_base: Rc<G>,
) where
    S: Fn() + 'static,
    F: Fn() + 'static,
    G: Fn() + 'static,
{
    row.connect_active_notify(move |row| {
        if updating.get() {
            return;
        }
        apply(row.is_active());
        sync_controls();
        sync();
        refresh_base();
    });
}

fn bind_field_switch<S, F, G>(
    row: &adw::SwitchRow,
    updating: Rc<Cell<bool>>,
    document: Arc<Document>,
    apply: fn(&mut CatalogFields, bool),
    sync_controls: Rc<S>,
    sync: Rc<F>,
    refresh_base: Rc<G>,
) where
    S: Fn() + 'static,
    F: Fn() + 'static,
    G: Fn() + 'static,
{
    bind_switch(
        row,
        updating,
        move |active| {
            let mut fields = document.fields();
            apply(&mut fields, active);
            document.set_fields(fields);
        },
        sync_controls,
        sync,
        refresh_base,
    );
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

#[derive(Clone)]
struct DetailControls {
    kind: DetailKind,
    template_field: TemplateField,
    button: gtk::MenuButton,
    color: gtk::ColorDialogButton,
    size: gtk::SpinButton,
    template: gtk::Entry,
    preview: gtk::Label,
}

#[allow(clippy::too_many_arguments)]
fn detail_controls(
    kind: DetailKind,
    template_field: TemplateField,
    title: &str,
    template_hint: &str,
    color_value: u32,
    size_value: f64,
    max_size: f64,
    template_value: &str,
) -> DetailControls {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&label(title, "heading"));

    let color_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let color_label = label("Cor", "dim-label");
    color_label.set_hexpand(true);
    color_label.set_halign(gtk::Align::Start);
    let color = color_button(&format!("Cor de {title}"), color_value);
    color_line.append(&color_label);
    color_line.append(&color);
    content.append(&color_line);

    let size_line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let size_label = label("Tamanho", "dim-label");
    size_label.set_hexpand(true);
    size_label.set_halign(gtk::Align::Start);
    let size = gtk::SpinButton::with_range(6., max_size, 0.5);
    size.set_digits(1);
    size.set_value(size_value);
    size.set_valign(gtk::Align::Center);
    size.update_property(&[gtk::accessible::Property::Label(&format!(
        "Tamanho de {title}"
    ))]);
    size_line.append(&size_label);
    size_line.append(&size);
    content.append(&size_line);

    let template_label = label("Modelo do texto", "dim-label");
    template_label.set_halign(gtk::Align::Start);
    content.append(&template_label);
    let template = gtk::Entry::builder()
        .text(template_value)
        .placeholder_text(template_hint)
        .hexpand(true)
        .build();
    template.update_property(&[gtk::accessible::Property::Label(&format!(
        "Modelo de texto para {title}"
    ))]);
    content.append(&template);
    let preview = label("", "dim-label");
    preview.set_wrap(true);
    preview.set_halign(gtk::Align::Start);
    content.append(&preview);

    let popover = gtk::Popover::new();
    popover.set_child(Some(&content));
    let button = gtk::MenuButton::new();
    button.set_icon_name("emblem-system-symbolic");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some("Cor, tamanho e modelo do texto"));
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "Personalizar {title}"
    ))]);
    button.set_popover(Some(&popover));
    DetailControls {
        kind,
        template_field,
        button,
        color,
        size,
        template,
        preview,
    }
}

fn sidebar_page() -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    page.set_margin_top(10);
    page.set_margin_bottom(14);
    page.set_margin_start(6);
    page.set_margin_end(6);
    page
}

fn sidebar_scroll(page: &gtk::Box) -> gtk::ScrolledWindow {
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_child(Some(page));
    scroll
}

fn spin_row(
    title: &str,
    min: f64,
    max: f64,
    step: f64,
    value: f64,
) -> (adw::ActionRow, gtk::SpinButton) {
    let spin = gtk::SpinButton::with_range(min, max, step);
    spin.set_digits(1);
    spin.set_value(value);
    spin.set_valign(gtk::Align::Center);
    spin.update_property(&[gtk::accessible::Property::Label(title)]);
    let row = adw::ActionRow::builder()
        .title(title)
        .activatable_widget(&spin)
        .build();
    row.add_suffix(&spin);
    (row, spin)
}

fn color_button(title: &str, color: u32) -> gtk::ColorDialogButton {
    let dialog = gtk::ColorDialog::new();
    dialog.set_with_alpha(false);
    let button = gtk::ColorDialogButton::new(Some(dialog));
    button.set_rgba(&hex_to_rgba(color));
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(title));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button
}

fn color_row(title: &str, color: u32) -> (adw::ActionRow, gtk::ColorDialogButton) {
    let button = color_button(title, color);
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

fn format_price_input(value: f64) -> String {
    format!("{value:.2}").replace('.', ",")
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
}
