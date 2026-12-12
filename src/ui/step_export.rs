use super::{Outcome, label, result, work};
use crate::{
    pec::Design,
    step_export::{Document, Layout, OutputFormat, export},
    stitch_steps::ColorOverrides,
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{
    cell::Cell,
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
    File(PathBuf),
    Snapshot(Arc<Design>, ColorOverrides),
}

pub(super) fn choose(window: &gtk::Window, source: Source, filename: &str) {
    let preview = adw::Window::builder()
        .title("Exportar etapas de cor")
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
    let title = filename.to_string();
    work(
        move || {
            let (design, colors) = match source {
                Source::File(path) => (
                    Arc::new(result(Design::read_simulation(&path))?),
                    ColorOverrides::new(),
                ),
                Source::Snapshot(design, colors) => (design, colors),
            };
            result(Document::new(design, colors, title).map(Arc::new))
        },
        {
            let filename = filename.to_string();
            move |out| {
                let Some(preview) = weak.upgrade() else {
                    return;
                };
                body.remove(&loading);
                match out {
                    Ok(document) => configure(&preview, &body, &save, document, &filename),
                    Err(e) => {
                        let message = adw::StatusPage::builder()
                            .icon_name("dialog-error-symbolic")
                            .title("Prévia indisponível")
                            .description(e)
                            .hexpand(true)
                            .build();
                        body.append(&message);
                    }
                }
            }
        },
    );
}

fn configure(
    window: &adw::Window,
    body: &gtk::Box,
    save: &gtk::Button,
    document: Arc<Document>,
    filename: &str,
) {
    let pane = gtk::Box::new(gtk::Orientation::Vertical, 8);
    pane.set_hexpand(true);
    pane.set_margin_top(12);
    pane.set_margin_bottom(12);
    pane.set_margin_start(12);
    pane.set_margin_end(12);
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .hexpand(true)
        .vexpand(true)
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
    let navigation = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    navigation.set_halign(gtk::Align::Center);
    let previous = super::icon("go-previous-symbolic", "Etapa anterior");
    let next = super::icon("go-next-symbolic", "Próxima etapa");
    let index = gtk::SpinButton::with_range(1., document.len() as f64, 1.);
    index.update_property(&[gtk::accessible::Property::Label("Etapa da prévia")]);
    let swatch = gtk::DrawingArea::new();
    swatch.set_content_width(14);
    swatch.set_content_height(14);
    swatch.set_valign(gtk::Align::Center);
    let rgb_label = label("", "dim-label");
    navigation.append(&previous);
    navigation.append(&index);
    navigation.append(&label(&format!("/ {}", document.len()), "dim-label"));
    navigation.append(&next);
    navigation.append(&swatch);
    navigation.append(&rgb_label);
    pane.append(&navigation);
    body.append(&pane);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));

    let format = gtk::DropDown::from_strings(&["PDF", "PNG", "JPG"]);
    let layout =
        gtk::DropDown::from_strings(&["Etapas separadas", "Prancha em grade", "Prancha em lista"]);
    let columns = gtk::SpinButton::with_range(1., document.len().clamp(1, 12) as f64, 1.);
    columns.set_value((document.len() as f64).sqrt().round().clamp(1., 12.));
    format.set_valign(gtk::Align::Center);
    layout.set_valign(gtk::Align::Center);
    columns.set_valign(gtk::Align::Center);
    let basename = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("matriz");
    let description = label("", "dim-label");
    description.set_wrap(true);
    let group = adw::PreferencesGroup::builder()
        .title("Configurações")
        .build();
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
        .text(format!("{basename}-etapas"))
        .build();
    group.add(&name_row);
    let side = gtk::Box::new(gtk::Orientation::Vertical, 12);
    side.set_margin_top(18);
    side.set_margin_bottom(12);
    side.set_margin_start(12);
    side.set_margin_end(12);
    side.set_width_request(295);
    side.append(&group);
    side.append(&description);
    body.append(&side);
    let selected_layout = {
        let (layout, columns) = (layout.downgrade(), columns.downgrade());
        move || {
            let layout = layout.upgrade()?;
            let columns = columns.upgrade()?;
            Some(match layout.selected() {
                1 => Layout::Sheet {
                    columns: columns.value_as_int() as usize,
                },
                2 => Layout::List,
                _ => Layout::Separate,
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
        let (format, description, document) = (
            format.downgrade(),
            description.downgrade(),
            document.clone(),
        );
        let selected_layout = selected_layout.clone();
        move || {
            let (Some(format), Some(description), Some(layout)) =
                (format.upgrade(), description.upgrade(), selected_layout())
            else {
                return;
            };
            let format = selected_format(&format);
            description.set_text(&match (layout, format) {
                (Layout::Sheet { .. } | Layout::List, OutputFormat::Pdf) => {
                    "Um PDF de uma página com todas as etapas.".into()
                }
                (Layout::Sheet { .. } | Layout::List, _) => {
                    format!("Uma imagem .{} com todas as etapas.", format.extension())
                }
                (Layout::Separate, OutputFormat::Pdf) => {
                    format!("Um PDF com {} páginas.", document.len())
                }
                (Layout::Separate, _) => format!(
                    "Uma pasta com {} imagens numeradas .{}.",
                    document.len(),
                    format.extension()
                ),
            });
        }
    };
    let color = Rc::new(Cell::new(0));
    {
        let color = color.clone();
        swatch.set_draw_func(move |_, cr, w, h| {
            crate::stitch_steps::rgb(cr, color.get());
            cr.rectangle(0., 0., f64::from(w), f64::from(h));
            let _ = cr.fill();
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
    let request = Rc::new(Cell::new(0u64));
    let redraw = {
        let document = document.clone();
        let selected_layout = selected_layout.clone();
        let (picture, loading, message, index) = (
            picture.downgrade(),
            loading.downgrade(),
            message.downgrade(),
            index.downgrade(),
        );
        let (navigation, columns_row, previous, next, swatch, rgb_label) = (
            navigation.downgrade(),
            columns_row.downgrade(),
            previous.downgrade(),
            next.downgrade(),
            swatch.downgrade(),
            rgb_label.downgrade(),
        );
        let describe = describe.clone();
        Rc::new(move || {
            let (Some(index), Some(layout)) = (index.upgrade(), selected_layout()) else {
                return;
            };
            let page = index.value_as_int() as usize - 1;
            let separate = layout == Layout::Separate;
            if let Some(nav) = navigation.upgrade() {
                nav.set_visible(separate);
            }
            if let Some(row) = columns_row.upgrade() {
                row.set_visible(matches!(layout, Layout::Sheet { .. }));
            }
            if let Some(button) = previous.upgrade() {
                button.set_sensitive(page > 0);
            }
            if let Some(button) = next.upgrade() {
                button.set_sensitive(page + 1 < document.len());
            }
            color.set(document.step_color(page));
            if let Some(swatch) = swatch.upgrade() {
                swatch.queue_draw();
            }
            if let Some(label) = rgb_label.upgrade() {
                label.set_text(&format!("#{:06X}", color.get()));
            }
            describe();
            if let Some(spinner) = loading.upgrade() {
                spinner.start();
            }
            let token = request.get() + 1;
            request.set(token);
            let (request, picture, loading, message, document) = (
                request.clone(),
                picture.clone(),
                loading.clone(),
                message.clone(),
                document.clone(),
            );
            glib::timeout_add_local_once(Duration::from_millis(80), move || {
                if request.get() != token || picture.upgrade().is_none() {
                    return;
                }
                work(
                    move || result(document.preview(layout, page)),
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
    {
        let redraw = redraw.clone();
        index.connect_value_changed(move |_| redraw());
    }
    {
        let redraw = redraw.clone();
        layout.connect_selected_notify(move |_| redraw());
    }
    {
        let redraw = redraw.clone();
        columns.connect_value_changed(move |_| redraw());
    }
    format.connect_selected_notify(move |_| describe());
    redraw();
    save.set_sensitive(true);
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
    let dialog = adw::AlertDialog::new(Some("Exportando etapas de cor"), None);
    let status = label("Preparando sequência…", "");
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
            status.set_text(&format!("{current} de {total} etapas renderizadas"));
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
            // Capture cancellation before the dialog closes.
            let cancelled = progress.cancel.load(Ordering::Relaxed);
            dialog.force_close();
            match out {
                Ok(path) => notice(&window, "Etapas exportadas", &path.to_string_lossy()),
                Err(e) if !cancelled => notice(&window, "Não foi possível exportar", &e),
                Err(_) => {}
            }
        },
    );
}
