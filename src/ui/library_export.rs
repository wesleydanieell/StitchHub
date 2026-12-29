use super::{Outcome, label, result, work};
use crate::{
    library::{Entry, Library},
    library_export::{Document, Layout, OutputFormat, export, page_size},
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::PathBuf,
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

pub(super) fn choose(window: &gtk::Window, source: Source) {
    let preview = adw::Window::builder()
        .title("Exportar catálogo")
        .transient_for(window)
        .modal(true)
        .default_width(900)
        .default_height(730)
        .build();
    let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    let save = gtk::Button::with_label("Exportar…");
    save.add_css_class("suggested-action");
    save.set_sensitive(false);
    header.pack_end(&save);
    base.append(&header);
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    base.append(&body);
    preview.set_content(Some(&base));
    let loading = gtk::Spinner::new();
    loading.set_hexpand(true);
    loading.set_vexpand(true);
    loading.set_halign(gtk::Align::Center);
    loading.set_valign(gtk::Align::Center);
    loading.start();
    body.append(&loading);
    preview.present();
    let weak = preview.downgrade();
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
            let Some(preview) = weak.upgrade() else {
                return;
            };
            body.remove(&loading);
            match out {
                Ok(document) => configure(&preview, &body, &save, document),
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

fn configure(window: &adw::Window, body: &gtk::Box, save: &gtk::Button, document: Arc<Document>) {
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
    let select_all = gtk::Button::with_label("Incluir todas");
    select_all.add_css_class("flat");
    let clear_all = gtk::Button::with_label("Excluir todas");
    clear_all.add_css_class("flat");
    let selection_toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    selection_toolbar.append(&count_label);
    selection_toolbar.append(&select_all);
    selection_toolbar.append(&clear_all);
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
    let frame = gtk::Overlay::new();
    frame.add_css_class("card");
    picture.set_margin_top(10);
    picture.set_margin_bottom(10);
    picture.set_margin_start(10);
    picture.set_margin_end(10);
    frame.set_child(Some(&picture));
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
    let pages = document
        .preview_page_count(Layout::Grid {
            columns: default_columns,
        })
        .max(1);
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
    format.set_valign(gtk::Align::Center);
    layout.set_valign(gtk::Align::Center);
    columns.set_valign(gtk::Align::Center);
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
    let name_row = adw::EntryRow::builder()
        .title("Nome do arquivo")
        .text(format!("{}-catalogo", slug(&document.title())))
        .build();
    group.add(&name_row);

    let side = gtk::Box::new(gtk::Orientation::Vertical, 12);
    side.set_margin_top(18);
    side.set_margin_bottom(12);
    side.set_margin_start(12);
    side.set_margin_end(12);
    side.set_width_request(310);
    side.append(&group);
    side.append(&description);
    body.append(&side);

    let selected_layout = {
        let (layout, columns) = (layout.downgrade(), columns.downgrade());
        move || {
            let layout = layout.upgrade()?;
            let columns = columns.upgrade()?;
            Some(match layout.selected() {
                0 => Layout::Grid {
                    columns: columns.value_as_int().clamp(1, 6) as usize,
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
        let (format, layout, columns_row, description, document) = (
            format.downgrade(),
            layout.downgrade(),
            columns_row.downgrade(),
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

    let request = Rc::new(std::cell::Cell::new(0u64));
    let selected_items = Rc::new(RefCell::new(HashSet::<usize>::new()));
    let anchor = Rc::new(Cell::new(None::<usize>));
    let redraw = {
        let document = document.clone();
        let selected_layout = selected_layout.clone();
        let request = request.clone();
        let selected_items = selected_items.clone();
        let anchor = anchor.clone();
        let (picture, loading, message, index) = (
            picture.downgrade(),
            loading.downgrade(),
            message.downgrade(),
            index.downgrade(),
        );
        let (previous, next) = (previous.downgrade(), next.downgrade());
        Rc::new(move || {
            let (Some(index), Some(layout)) = (index.upgrade(), selected_layout()) else {
                return;
            };
            let pages = document.preview_page_count(layout).max(1);
            let page = (index.value_as_int() as usize)
                .saturating_sub(1)
                .min(pages - 1);
            if let Some(button) = previous.upgrade() {
                button.set_sensitive(page > 0);
            }
            if let Some(button) = next.upgrade() {
                button.set_sensitive(page + 1 < pages);
            }
            if let Some(spinner) = loading.upgrade() {
                spinner.start();
            }
            let token = request.get() + 1;
            request.set(token);
            let selection = selected_items.borrow().iter().copied().collect::<Vec<_>>();
            let anchor = anchor.get();
            let (request, picture, loading, message, document) = (
                request.clone(),
                picture.clone(),
                loading.clone(),
                message.clone(),
                document.clone(),
            );
            glib::timeout_add_local_once(Duration::from_millis(20), move || {
                if request.get() != token || picture.upgrade().is_none() {
                    return;
                }
                work(
                    move || result(document.preview_state(layout, page, &selection, anchor)),
                    move |out| {
                        if request.get() != token {
                            return;
                        }
                        if let Some(spinner) = loading.upgrade() {
                            spinner.stop();
                        }
                        if let (Some(picture), Some(message)) =
                            (picture.upgrade(), message.upgrade())
                        {
                            match out.and_then(|png| {
                                gdk::Texture::from_bytes(&glib::Bytes::from_owned(png))
                                    .map_err(|e| e.to_string())
                            }) {
                                Ok(texture) => {
                                    picture.set_paintable(Some(&texture));
                                    message.set_visible(false);
                                }
                                Err(e) => {
                                    picture.set_paintable(gdk::Paintable::NONE);
                                    message.set_text(&e);
                                    message.set_visible(true);
                                }
                            }
                        }
                    },
                );
            });
        })
    };
    let sync = {
        let (document, selected_layout, describe, redraw) = (
            document.clone(),
            selected_layout.clone(),
            describe.clone(),
            redraw.clone(),
        );
        let (index, total_label, count_label, status_label, save) = (
            index.downgrade(),
            total_label.downgrade(),
            count_label.downgrade(),
            status_label.downgrade(),
            save.downgrade(),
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
                index.set_range(1., pages as f64);
                if index.value_as_int() != current {
                    index.set_value(current as f64);
                }
                total_label.set_text(&format!("/ {pages}"));
            }
            describe();
            redraw();
        })
    };
    {
        let (document, sync) = (document.clone(), sync.clone());
        select_all.connect_clicked(move |_| {
            document.set_all_included(true);
            sync();
        });
    }
    {
        let (document, sync) = (document.clone(), sync.clone());
        clear_all.connect_clicked(move |_| {
            document.set_all_included(false);
            sync();
        });
    }
    {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(1);
        let (document, selected_layout, picture_weak, index, anchor, selected_items, sync) = (
            document.clone(),
            selected_layout.clone(),
            picture.downgrade(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync.clone(),
        );
        gesture.connect_pressed(move |gesture, _, x, y| {
            let (Some(layout), Some(picture), Some(index)) =
                (selected_layout(), picture_weak.upgrade(), index.upgrade())
            else {
                return;
            };
            let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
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
        picture.add_controller(gesture);
    }
    {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(3);
        let (document, selected_layout, picture_weak, index, anchor, selected_items, sync) = (
            document.clone(),
            selected_layout.clone(),
            picture.downgrade(),
            index.downgrade(),
            anchor.clone(),
            selected_items.clone(),
            sync.clone(),
        );
        gesture.connect_pressed(move |_, _, x, y| {
            let (Some(layout), Some(picture), Some(index)) =
                (selected_layout(), picture_weak.upgrade(), index.upgrade())
            else {
                return;
            };
            let (width, height) = (f64::from(picture.width()), f64::from(picture.height()));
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
            pop.set_parent(&picture);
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
        picture.add_controller(gesture);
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
        let document = document.clone();
        let sync = sync.clone();
        price_row.connect_changed(move |row| match parse_price(row.text().as_str()) {
            Ok(price) => {
                row.remove_css_class("error");
                document.set_price_per_thousand(price);
                sync();
            }
            Err(()) => row.add_css_class("error"),
        });
    }
    {
        let redraw = redraw.clone();
        index.connect_value_changed(move |_| redraw());
    }
    {
        let sync = sync.clone();
        layout.connect_selected_notify(move |_| sync());
    }
    {
        let sync = sync.clone();
        columns.connect_value_changed(move |_| sync());
    }
    {
        let describe = describe.clone();
        format.connect_selected_notify(move |_| describe());
    }
    {
        let document = document.clone();
        let sync = sync.clone();
        title_row.connect_changed(move |row| {
            document.set_title(row.text().as_str());
            sync();
        });
    }
    for (button, delta) in [(&previous, -1.), (&next, 1.)] {
        let index = index.downgrade();
        button.connect_clicked(move |_| {
            if let Some(index) = index.upgrade() {
                index.set_value(index.value() + delta);
            }
        });
    }
    sync();
    let weak = window.downgrade();
    save.connect_clicked(move |_| {
        let (Some(window), Some(layout)) = (weak.upgrade(), selected_layout()) else {
            return;
        };
        let window = window.upcast::<gtk::Window>();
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
