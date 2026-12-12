use super::{Source, Ui, clear, label, name, result, work};
use crate::library::{Favorite, Library};
use adw::prelude::*;
use gtk::glib;
use std::path::Path;

pub(super) fn start(ui: &Ui) {
    let ui = ui.clone();
    glib::timeout_add_local(std::time::Duration::from_secs(15), move || {
        if !ui.window.is_visible() {
            return glib::ControlFlow::Break;
        }
        if !ui.state.borrow().busy && !ui.file_drag_active.get() {
            refresh(&ui, true);
        }
        glib::ControlFlow::Continue
    });
}

pub(super) fn refresh(ui: &Ui, prune: bool) {
    let token = ui.favorite_request.get() + 1;
    ui.favorite_request.set(token);
    let u = ui.clone();
    work(
        move || {
            result(Library::open().and_then(|mut db| {
                if prune {
                    db.prune_favorites()
                } else {
                    db.favorites()
                }
            }))
        },
        move |out| {
            if u.favorite_request.get() != token {
                return;
            }
            match out {
                Ok(items) => update(&u, items),
                Err(e) => u.report(&format!("Favoritos · {e}")),
            }
        },
    );
}

fn update(ui: &Ui, items: Vec<Favorite>) {
    let (changed, added_file, selected_view) = {
        let mut state = ui.state.borrow_mut();
        let changed = state.favorites != items;
        let added_file = changed && state.source == Source::FavoriteFiles && {
            let previous = state
                .favorites
                .iter()
                .map(|item| &item.path)
                .collect::<std::collections::HashSet<_>>();
            items
                .iter()
                .any(|item| !item.directory && !previous.contains(&item.path))
        };
        state.favorites = items;
        (changed, added_file, state.source == Source::FavoriteFiles)
    };
    if changed && ui.favorite_panel.parent().is_some() {
        render(ui);
    }
    if added_file && selected_view {
        ui.open_source(Source::FavoriteFiles);
    } else if changed && selected_view {
        let selected = ui.selected_files();
        let mut state = ui.state.borrow_mut();
        let paths = state
            .favorites
            .iter()
            .filter(|item| !item.directory)
            .map(|item| item.path.clone())
            .collect::<std::collections::HashSet<_>>();
        state.entries.retain(|entry| paths.contains(&entry.path));
        drop(state);
        ui.render_with_selection(selected);
    } else if changed {
        ui.render();
    }
}

pub(super) fn render(ui: &Ui) {
    clear(&ui.favorite_panel);
    let count = ui
        .state
        .borrow()
        .favorites
        .iter()
        .filter(|item| !item.directory)
        .count();
    let files = gtk::Button::new();
    files.add_css_class("tree-button");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 7);
    row.append(&gtk::Image::from_icon_name("starred-symbolic"));
    let title = label("Matrizes favoritas", "");
    title.set_hexpand(true);
    row.append(&title);
    row.append(&label(&count.to_string(), "dim-label"));
    files.set_child(Some(&row));
    files.update_property(&[gtk::accessible::Property::Label("Matrizes favoritas")]);
    files.add_css_class("flat");
    if ui.state.borrow().source == Source::FavoriteFiles {
        files.add_css_class("tree-current");
    }
    let u = ui.clone();
    files.connect_clicked(move |_| u.navigate(Source::FavoriteFiles));
    ui.favorite_panel.append(&files);
    let state = ui.state.borrow();
    let mut folders = state
        .favorites
        .iter()
        .filter(|item| item.directory)
        .peekable();
    if folders.peek().is_some() {
        ui.favorite_panel
            .append(&super::sidebar_heading("Pastas favoritas"));
    }
    for item in folders {
        let path = item.path.clone();
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("tree-button");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        row.append(&gtk::Image::from_icon_name("folder-symbolic"));
        let title = label(&name(&path), "");
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_hexpand(true);
        row.append(&title);
        button.set_child(Some(&row));
        button.set_tooltip_text(Some(&path.to_string_lossy()));
        let u = ui.clone();
        let target = path.clone();
        button.connect_clicked(move |_| u.navigate(Source::Files(target.clone())));
        super::file_actions::attach_menu(ui, &button, move |u, menu, pop| {
            super::file_actions::location_actions(u, menu, pop, &path, true);
        });
        ui.favorite_panel.append(&button);
    }
}

pub(super) fn action(ui: &Ui, item: Favorite, active: bool) {
    if ui.state.borrow().file_operation {
        ui.report("Aguarde a operação de arquivos.");
        return;
    }
    let u = ui.clone();
    work(
        move || result(Library::open().and_then(|db| db.set_favorite(&item, active))),
        move |out| match out {
            Ok(()) => {
                refresh(&u, false);
                u.report(if active {
                    "Adicionado aos favoritos"
                } else {
                    "Removido dos favoritos"
                });
            }
            Err(e) => u.report(&format!("Favoritos · {e}")),
        },
    );
}

pub(super) fn button(ui: &Ui, path: &Path, directory: bool, active: bool) -> gtk::Button {
    let (icon, title) = presentation(active);
    let button = super::icon(icon, title);
    button.add_css_class("flat");
    button.add_css_class("favorite-star");
    let u = ui.clone();
    let item = Favorite {
        path: path.to_path_buf(),
        directory,
    };
    button.connect_clicked(move |_| {
        action(&u, item.clone(), !active);
    });
    button
}

fn presentation(active: bool) -> (&'static str, &'static str) {
    if active {
        ("starred-symbolic", "Remover dos favoritos")
    } else {
        ("non-starred-symbolic", "Favoritar")
    }
}

pub(super) fn append(ui: &Ui, menu: &gtk::Box, pop: &gtk::Popover, item: Favorite) {
    let active = ui.state.borrow().favorites.contains(&item);
    let (icon, title) = presentation(active);
    let u = ui.clone();
    super::file_actions::menu_item(menu, pop, icon, title, move || {
        action(&u, item.clone(), !active)
    });
}
