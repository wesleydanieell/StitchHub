use super::{Source, Ui, label, result, scroll, work};
use adw::prelude::*;
use gtk::{gio, glib};
use std::{path::PathBuf, sync::mpsc};

pub(super) fn choose(ui: &Ui, sources: Vec<PathBuf>) {
    let dialog = adw::AlertDialog::new(
        Some("Exportar seleção como PES?"),
        Some(&format!(
            "{} matrizes selecionadas. A conversão é experimental e ainda não foi validada na máquina física. Arquivos existentes, nomes duplicados e formatos incompatíveis serão ignorados com indicação no resultado. Nenhum envio será iniciado.",
            sources.len()
        )),
    );
    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("choose", "Escolher pasta");
    dialog.set_response_appearance("choose", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    let u = ui.clone();
    dialog.connect_response(Some("choose"), move |_, _| {
        let picker = gtk::FileDialog::builder()
            .title("Pasta de destino dos arquivos PES")
            .build();
        if let Some(parent) = sources.first().and_then(|p| p.parent()) {
            picker.set_initial_folder(Some(&gio::File::for_path(parent)));
        }
        let u = u.clone();
        let sources = sources.clone();
        picker.select_folder(
            Some(&u.window.clone()),
            gio::Cancellable::NONE,
            move |out| {
                if let Ok(file) = out
                    && let Some(folder) = file.path()
                {
                    run(&u, sources, folder);
                }
            },
        );
    });
    dialog.present(Some(&ui.window));
}

fn run(ui: &Ui, sources: Vec<PathBuf>, folder: PathBuf) {
    let total = sources.len();
    let window = adw::Window::builder()
        .title("Exportação de matrizes")
        .transient_for(&ui.window)
        .modal(true)
        .default_width(620)
        .default_height(440)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&adw::HeaderBar::new());
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    let heading = label("Convertendo matrizes…", "title-2");
    body.append(&heading);
    let dest = label(&folder.display().to_string(), "dim-label");
    dest.set_wrap(true);
    body.append(&dest);
    let progress = gtk::ProgressBar::new();
    progress.set_show_text(true);
    body.append(&progress);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    body.append(&scroll(&list));
    let close = gtk::Button::with_label("Fechar");
    close.set_sensitive(false);
    close.set_halign(gtk::Align::End);
    body.append(&close);
    let weak = window.downgrade();
    close.connect_clicked(move |_| {
        if let Some(w) = weak.upgrade() {
            w.close();
        }
    });
    let button = close.clone();
    window.connect_close_request(move |_| {
        if button.is_sensitive() {
            glib::Propagation::Proceed
        } else {
            glib::Propagation::Stop
        }
    });
    root.append(&body);
    window.set_content(Some(&root));
    window.present();
    let (tx, rx) = mpsc::channel::<(usize, String)>();
    let bar = progress.clone();
    let done = close.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
        if done.is_sensitive() {
            return glib::ControlFlow::Break;
        }
        if let Some((i, name)) = rx.try_iter().last() {
            bar.set_fraction(i as f64 / total as f64);
            bar.set_text(Some(&format!("{} / {} · {}", i + 1, total, name)));
        }
        glib::ControlFlow::Continue
    });
    let destination = folder.clone();
    let u = ui.clone();
    work(
        move || {
            result(crate::pes_writer::convert_batch(
                &sources,
                &destination,
                |i, path| {
                    let _ = tx.send((i, super::name(path)));
                },
            ))
        },
        move |out| {
            match out {
                Ok(rows) => {
                    let success = rows.iter().filter(|r| r.outcome.is_ok()).count();
                    heading.set_text(&format!("{success} de {} matrizes exportadas", rows.len()));
                    for r in rows {
                        let (detail, icon, class) = match r.outcome {
                            Ok(path) => (
                                format!("Salvo: {}", super::name(&path)),
                                "emblem-ok-symbolic",
                                "success",
                            ),
                            Err(e) => (e, "dialog-warning-symbolic", "warning"),
                        };
                        let row = adw::ActionRow::builder()
                            .title(glib::markup_escape_text(&super::name(&r.source)))
                            .subtitle(glib::markup_escape_text(&detail))
                            .build();
                        row.set_tooltip_text(Some(&r.source.display().to_string()));
                        let image = gtk::Image::from_icon_name(icon);
                        image.add_css_class(class);
                        row.add_prefix(&image);
                        list.append(&row);
                    }
                    progress.set_fraction(1.);
                    progress.set_text(Some(&format!(
                        "{success} exportadas · {} não exportadas",
                        total - success
                    )));
                    let current = u.state.borrow().source.clone();
                    if success > 0 && matches!(&current,Source::Files(path) if path==&folder) {
                        u.navigate(current);
                    }
                    u.report(&format!("{success} de {total} matrizes exportadas"));
                }
                Err(e) => {
                    heading.set_text("Não foi possível exportar");
                    progress.set_text(Some(&e));
                }
            }
            close.set_sensitive(true);
        },
    );
}
