use super::{Ui, label, result, scroll, work};
use crate::queue::Receipt;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

fn date(receipt: &Receipt) -> String {
    receipt
        .received_at
        .and_then(|t| glib::DateTime::from_unix_local(t).ok())
        .and_then(|d| d.format("%d/%m/%Y · %H:%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Data não registrada".into())
}

fn render(list: &gtk::ListBox, rows: &[Receipt], query: &str, status: &gtk::Label) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let query = query.to_lowercase();
    let mut count = 0;
    for r in rows {
        if !format!("{} {} {} {}", r.name, r.host, r.detail, r.machine_id)
            .to_lowercase()
            .contains(&query)
        {
            continue;
        }
        count += 1;
        let expander = adw::ExpanderRow::builder()
            .title(glib::markup_escape_text(&r.name))
            .subtitle(glib::markup_escape_text(&format!(
                "{} · {}",
                date(r),
                r.host
            )))
            .build();
        let icon = gtk::Image::from_icon_name("emblem-ok-symbolic");
        icon.add_css_class("success");
        expander.add_prefix(&icon);
        let state = adw::ActionRow::builder()
            .title(if r.state == "confirmed" {
                "Recebido pela máquina"
            } else {
                "Confirmado pelo operador"
            })
            .subtitle(glib::markup_escape_text(&format!(
                "{} · {:.1} KiB",
                r.detail,
                r.bytes as f64 / 1024.
            )))
            .build();
        expander.add_row(&state);
        expander.add_row(
            &adw::ActionRow::builder()
                .title("Identidade de destino")
                .subtitle(glib::markup_escape_text(&r.machine_id))
                .build(),
        );
        list.append(&expander);
    }
    status.set_text(&if rows.is_empty() {
        "Nenhuma transferência concluída.".into()
    } else {
        format!("{count} de {} transferências", rows.len())
    });
}

pub(super) fn show(ui: &Ui) {
    let window = adw::Window::builder()
        .title("Histórico de transferências")
        .transient_for(&ui.window)
        .default_width(620)
        .default_height(510)
        .modal(true)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&adw::HeaderBar::new());
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(16);
    body.set_margin_bottom(16);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.append(&label("Histórico de transferências", "title-2"));
    let hint = label(
        "Recebimentos registrados pelo StitchHub. Recebido não significa bordado concluído.",
        "dim-label",
    );
    hint.set_wrap(true);
    body.append(&hint);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Buscar matriz, destino ou registro")
        .build();
    body.append(&search);
    let status = label("Carregando histórico…", "caption");
    body.append(&status);
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    body.append(&scroll(&list));
    root.append(&body);
    body.set_vexpand(true);
    window.set_content(Some(&root));
    window.present();
    work(
        || result(crate::queue::history()),
        move |out| match out {
            Ok(rows) => {
                let rows = Rc::new(rows);
                render(&list, &rows, &search.text(), &status);
                search.connect_search_changed(move |s| render(&list, &rows, &s.text(), &status));
            }
            Err(e) => status.set_text(&e),
        },
    );
}
