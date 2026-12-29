use super::{Source, Ui, label, result, work};
use crate::{
    file_ops::{self, FileResult, Operation},
    library::{FAVORITE_PATHS_LOCK, Library},
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::path::{Path, PathBuf};

// Private payload: only drags originating in StitchHub may move files.
#[derive(Clone, glib::Boxed)]
#[boxed_type(name = "StitchHubDesignDrag")]
enum DesignDrag {
    Files(Vec<PathBuf>),
    Folder(PathBuf),
}

impl DesignDrag {
    fn can_drop(&self, folder: &Path) -> bool {
        match self {
            Self::Files(paths) => can_move(paths, folder),
            Self::Folder(path) => path.parent() != Some(folder) && !folder.starts_with(path),
        }
    }
}

pub(super) fn folder_drag_content(path: &Path) -> gdk::ContentProvider {
    gdk::ContentProvider::for_value(&DesignDrag::Folder(path.to_path_buf()).to_value())
}

pub(super) fn drag_content(paths: Vec<PathBuf>) -> Option<gdk::ContentProvider> {
    if paths.is_empty() {
        return None;
    }
    let files = paths.iter().map(gio::File::for_path).collect::<Vec<_>>();
    Some(gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()),
        gdk::ContentProvider::for_value(&DesignDrag::Files(paths).to_value()),
    ]))
}

fn can_move(paths: &[PathBuf], folder: &Path) -> bool {
    !paths.is_empty() && paths.iter().any(|p| p.parent() != Some(folder))
}

pub(super) fn folder_drop(ui: &Ui, button: &gtk::Button, folder: PathBuf) {
    // COPY is the transport action, not a filesystem copy: the private
    // receiver performs the move itself. External FileList targets retain
    // copy semantics and cannot request deletion of the source.
    let target = gtk::DropTarget::new(DesignDrag::static_type(), gdk::DragAction::COPY);
    target.set_preload(true);
    for enter in [true, false] {
        let (u, weak, folder) = (ui.clone(), button.downgrade(), folder.clone());
        let feedback = move |target: &gtk::DropTarget, _, _| {
            let Some(button) = weak.upgrade() else {
                return gdk::DragAction::empty();
            };
            let allowed = !u.state.borrow().busy
                && target
                    .value()
                    .is_none_or(|v| v.get::<DesignDrag>().is_ok_and(|d| d.can_drop(&folder)));
            if allowed {
                button.add_css_class("folder-drop-active");
                u.report(&format!("Solte para mover para {}", super::name(&folder)));
                gdk::DragAction::COPY
            } else {
                button.remove_css_class("folder-drop-active");
                gdk::DragAction::empty()
            }
        };
        if enter {
            target.connect_enter(feedback);
        } else {
            target.connect_motion(feedback);
        }
    }
    let weak = button.downgrade();
    let status = ui.status.downgrade();
    let hint = format!("Solte para mover para {}", super::name(&folder));
    target.connect_leave(move |_| {
        if let Some(button) = weak.upgrade() {
            button.remove_css_class("folder-drop-active");
        }
        if let Some(status) = status.upgrade()
            && status.text() == hint
        {
            status.set_text("Pronto");
        }
    });
    let (u, weak) = (ui.clone(), button.downgrade());
    target.connect_drop(move |_, value, _, _| {
        if let Some(button) = weak.upgrade() {
            button.remove_css_class("folder-drop-active");
        }
        let Ok(payload) = value.get::<DesignDrag>() else {
            return false;
        };
        if u.state.borrow().busy || !payload.can_drop(&folder) {
            return false;
        }
        let (u, folder) = (u.clone(), folder.clone());
        glib::idle_add_local_once(move || match payload {
            DesignDrag::Files(paths) => {
                let paths = paths
                    .into_iter()
                    .filter(|p| p.parent() != Some(folder.as_path()))
                    .collect::<Vec<_>>();
                execute_inner(&u, Completion::Drop, move || {
                    result(file_ops::batch(Operation::Move, &paths, &folder))
                });
            }
            DesignDrag::Folder(path) => {
                execute_inner(&u, Completion::FolderDrop, move || {
                    let outcome = result((|| {
                        let roots = Library::open()?.roots()?;
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .ok_or("Nome da pasta não é UTF-8")?;
                        file_ops::relocate_folder(&path, &folder, name, &roots)
                    })());
                    Ok(vec![FileResult {
                        source: path,
                        moved: true,
                        outcome,
                    }])
                });
            }
        });
        true
    });
    button.add_controller(target);
}

#[derive(Clone)]
pub(super) struct Clipboard {
    operation: Operation,
    paths: Vec<PathBuf>,
}

fn destination(source: &Source) -> Option<PathBuf> {
    match source {
        Source::Files(path) => Some(path.clone()),
        _ => source.collection().map(|(_, path)| path.to_path_buf()),
    }
}

pub(super) fn stage(ui: &Ui, operation: Operation, paths: Vec<PathBuf>) {
    if paths.is_empty() || ui.state.borrow().busy {
        return;
    }
    let n = paths.len();
    ui.state.borrow_mut().clipboard = Some(Clipboard { operation, paths });
    ui.report(&format!(
        "{n} matriz(es) preparadas. Abra uma pasta e cole."
    ));
}
pub(super) fn rename_selected(ui: &Ui) {
    if ui.state.borrow().busy {
        return;
    }
    if let [path] = ui.selected_files().as_slice() {
        rename(ui, path.clone());
    }
}
pub(super) fn paste_current(ui: &Ui) {
    let folder = destination(&ui.state.borrow().source);
    if let Some(folder) = folder {
        paste(ui, folder);
    } else {
        ui.report("Abra uma pasta específica para colar matrizes.");
    }
}
fn paste(ui: &Ui, folder: PathBuf) {
    let clipboard = ui.state.borrow().clipboard.clone();
    if let Some(c) = clipboard {
        execute_inner(ui, Completion::Paste, move || {
            result(file_ops::batch(c.operation, &c.paths, &folder))
        });
    }
}

pub(super) fn menu_item(
    menu: &gtk::Box,
    pop: &gtk::Popover,
    icon: &str,
    title: &str,
    action: impl Fn() + 'static,
) {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("context-action");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&gtk::Image::from_icon_name(icon));
    row.append(&label(title, ""));
    button.set_child(Some(&row));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    let pop = pop.downgrade();
    button.connect_clicked(move |_| {
        if let Some(pop) = pop.upgrade() {
            pop.popdown();
            if pop.parent().is_some() {
                pop.unparent();
            }
        }
        action();
    });
    menu.append(&button);
}

pub(super) fn menu_separator(menu: &gtk::Box) {
    let separator = gtk::Separator::new(gtk::Orientation::Horizontal);
    separator.set_margin_top(3);
    separator.set_margin_bottom(3);
    menu.append(&separator);
}

pub(super) fn attach_menu(
    ui: &Ui,
    button: &impl IsA<gtk::Widget>,
    populate: impl Fn(&Ui, &gtk::Box, &gtk::Popover) + 'static,
) {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(3);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    gesture.connect_pressed(|g, _, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
    });
    let u = ui.clone();
    let anchor = button.upcast_ref::<gtk::Widget>().downgrade();
    gesture.connect_released(move |_, _, x, y| {
        let Some(anchor) = anchor.upgrade() else {
            return;
        };
        let pop = gtk::Popover::new();
        pop.set_parent(&anchor);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
        populate(&u, &menu, &pop);
        pop.set_child(Some(&menu));
        pop.connect_closed(|p| {
            if p.parent().is_some() {
                p.unparent();
            }
        });
        pop.popup();
    });
    button.add_controller(gesture);
}

pub(super) fn location_actions(
    ui: &Ui,
    menu: &gtk::Box,
    pop: &gtk::Popover,
    path: &Path,
    directory: bool,
) {
    let u = ui.clone();
    let target = path.to_path_buf();
    menu_item(
        menu,
        pop,
        "folder-open-symbolic",
        "Mostrar na pasta",
        move || {
            let u = u.clone();
            let target = target.clone();
            let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&target)));
            launcher.open_containing_folder(Some(&u.window), gio::Cancellable::NONE, {
                let u = u.clone();
                move |out| {
                    if out.is_err() {
                        let folder = if directory {
                            &target
                        } else {
                            target.parent().unwrap_or(&target)
                        };
                        launch(&u, folder);
                    }
                }
            });
        },
    );
    super::favorites::append(
        ui,
        menu,
        pop,
        crate::library::Favorite {
            path: path.to_path_buf(),
            directory,
        },
    );
}

pub(super) fn open_item(ui: &Ui, menu: &gtk::Box, pop: &gtk::Popover, path: &Path) {
    let (u, path) = (ui.clone(), path.to_path_buf());
    menu_item(
        menu,
        pop,
        "document-open-symbolic",
        "Abrir arquivo",
        move || {
            let preferred = u.state.borrow().preferences.open_app.clone();
            if let Some(id) = preferred {
                let outcome = gio::AppInfo::all()
                    .into_iter()
                    .find(|app| app.id().as_deref() == Some(id.as_str()))
                    .ok_or_else(|| "O aplicativo configurado não está disponível.".to_string())
                    .and_then(|app| {
                        let context =
                            gtk::prelude::WidgetExt::display(&u.window).app_launch_context();
                        app.launch(&[gio::File::for_path(&path)], Some(&context))
                            .map_err(|e| e.to_string())
                    });
                if let Err(e) = outcome {
                    u.report(&format!("Não foi possível abrir o arquivo · {e}"));
                }
            } else {
                launch(&u, &path);
            }
        },
    );
}

pub(super) fn application_settings(ui: &Ui) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Abertura de matrizes")
        .build();
    let mut apps = gio::AppInfo::all()
        .into_iter()
        .filter_map(|app| {
            let id = app.id()?.to_string();
            (app.should_show()
                && (app.supports_files() || app.supports_uris())
                && id != "io.github.stitchhub.StitchHub.desktop")
                .then(|| (id, app.display_name().to_string()))
        })
        .collect::<Vec<_>>();
    apps.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.clone()));
    apps.dedup_by(|a, b| a.0 == b.0);
    let preferred = ui.state.borrow().preferences.open_app.clone();
    if let Some(id) = preferred.as_ref()
        && !apps.iter().any(|(candidate, _)| candidate == id)
    {
        apps.push((id.clone(), format!("{id} (indisponível)")));
    }
    let names = std::iter::once("Padrão do sistema")
        .chain(apps.iter().map(|(_, name)| name.as_str()))
        .collect::<Vec<_>>();
    let model = gtk::StringList::new(&names);
    let selected = preferred
        .as_ref()
        .and_then(|id| apps.iter().position(|(candidate, _)| candidate == id))
        .map_or(0, |index| index as u32 + 1);
    let row = adw::ComboRow::builder()
        .title("Aplicativo para abrir matrizes")
        .enable_search(true)
        .model(&model)
        .selected(selected)
        .build();
    let u = ui.clone();
    row.connect_selected_notify(move |r| {
        let mut pref = u.state.borrow().preferences.clone();
        pref.open_app = r
            .selected()
            .checked_sub(1)
            .and_then(|i| apps.get(i as usize))
            .map(|(id, _)| id.clone());
        match pref.save() {
            Ok(()) => u.state.borrow_mut().preferences = pref,
            Err(e) => u.report(&e.to_string()),
        }
    });
    group.add(&row);
    group
}

fn launch(ui: &Ui, path: &Path) {
    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
    let u = ui.clone();
    launcher.launch(Some(&ui.window), gio::Cancellable::NONE, move |out| {
        if let Err(e) = out {
            u.report(&format!("Não foi possível abrir o item · {e}"));
        }
    });
}

pub(super) fn append(ui: &Ui, menu: &gtk::Box, pop: &gtk::Popover, paths: Vec<PathBuf>) {
    menu_separator(menu);
    for (icon, title, op) in [
        ("edit-cut-symbolic", "Recortar", Operation::Move),
        ("edit-copy-symbolic", "Copiar", Operation::Copy),
    ] {
        let (u, paths) = (ui.clone(), paths.clone());
        menu_item(menu, pop, icon, title, move || stage(&u, op, paths.clone()));
    }
    if let [path] = paths.as_slice() {
        let (u, path) = (ui.clone(), path.clone());
        menu_item(
            menu,
            pop,
            "document-edit-symbolic",
            "Renomear…",
            move || rename(&u, path.clone()),
        );
    }
    for (op, icon, title) in [
        (Operation::Copy, "edit-copy-symbolic", "Copiar para…"),
        (Operation::Move, "folder-move-symbolic", "Mover para…"),
    ] {
        let (u, paths) = (ui.clone(), paths.clone());
        menu_item(menu, pop, icon, title, move || {
            choose(&u, op, paths.clone())
        });
    }
}

fn rename(ui: &Ui, source: PathBuf) {
    let dialog = adw::AlertDialog::new(
        Some("Renomear matriz"),
        Some("A extensão do arquivo será preservada. Nenhum arquivo existente será substituído."),
    );
    let entry = gtk::Entry::builder()
        .text(source.file_stem().unwrap_or_default().to_string_lossy())
        .activates_default(true)
        .build();
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("apply", "Renomear");
    dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("apply"));
    dialog.set_close_response("cancel");
    let u = ui.clone();
    dialog.connect_response(Some("apply"), move |_, _| {
        let source = source.clone();
        let stem = entry.text().to_string();
        execute(&u, move || {
            Ok(vec![FileResult {
                outcome: file_ops::rename(&source, &stem).map_err(|e| e.to_string()),
                source,
                moved: true,
            }])
        });
    });
    dialog.present(Some(&ui.window));
}

fn choose(ui: &Ui, op: Operation, paths: Vec<PathBuf>) {
    let title = match op {
        Operation::Copy => "Copiar matrizes",
        Operation::Move => "Mover matrizes",
    };
    let dialog = adw::AlertDialog::new(
        Some(title),
        Some(&format!(
            "{} arquivo(s). Selecione ou informe a pasta de destino. Conflitos serão ignorados sem substituir arquivos.",
            paths.len()
        )),
    );
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let entry = gtk::Entry::builder()
        .placeholder_text("Caminho absoluto da pasta")
        .hexpand(true)
        .build();
    if let Some(parent) = paths.first().and_then(|p| p.parent()) {
        entry.set_text(&parent.to_string_lossy());
    }
    let browse = super::icon("folder-open-symbolic", "Escolher pasta");
    row.append(&entry);
    row.append(&browse);
    dialog.set_extra_child(Some(&row));
    let input = entry.clone();
    let window = ui.window.clone();
    browse.connect_clicked(move |_| {
        let picker = gtk::FileDialog::builder().title("Pasta de destino").build();
        let path = PathBuf::from(input.text().as_str());
        if path.is_absolute() {
            picker.set_initial_folder(Some(&gio::File::for_path(path)));
        }
        let input = input.clone();
        picker.select_folder(Some(&window), gio::Cancellable::NONE, move |out| {
            if let Ok(file) = out
                && let Some(path) = file.path()
            {
                input.set_text(&path.to_string_lossy());
            }
        });
    });
    dialog.add_response("cancel", "Cancelar");
    dialog.add_response(
        "apply",
        match op {
            Operation::Copy => "Copiar",
            Operation::Move => "Mover",
        },
    );
    dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    let u = ui.clone();
    dialog.connect_response(Some("apply"), move |_, _| {
        let folder = PathBuf::from(entry.text().as_str());
        let paths = paths.clone();
        execute(&u, move || result(file_ops::batch(op, &paths, &folder)));
    });
    dialog.present(Some(&ui.window));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FolderAction {
    Create,
    Rename,
    Move,
}

fn append_clipboard(ui: &Ui, menu: &gtk::Box, pop: &gtk::Popover, path: &Path) {
    let count = ui.state.borrow().clipboard.as_ref().map(|c| c.paths.len());
    if let Some(count) = count {
        let (u, path) = (ui.clone(), path.to_path_buf());
        menu_item(
            menu,
            pop,
            "edit-paste-symbolic",
            &format!("Colar nesta pasta ({count})"),
            move || {
                paste(&u, path.clone());
            },
        );
        let u = ui.clone();
        menu_item(
            menu,
            pop,
            "edit-clear-symbolic",
            "Limpar área de transferência",
            move || {
                if !u.state.borrow().busy {
                    u.state.borrow_mut().clipboard = None;
                    u.report("Área de transferência limpa");
                }
            },
        );
    }
}

pub(super) fn attach_background_menu(ui: &Ui, area: &gtk::Overlay) {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(3);
    let (u, weak) = (ui.clone(), area.downgrade());
    gesture.connect_released(move |g, _, x, y| {
        let Some(area) = weak.upgrade() else {
            return;
        };
        let mut hit = area.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(widget) = hit {
            if widget.has_css_class("design-card") || widget.is::<gtk::Scrollbar>() {
                return;
            }
            if widget == area {
                break;
            }
            hit = widget.parent();
        }
        let Some(path) = destination(&u.state.borrow().source) else {
            return;
        };
        if u.state.borrow().busy {
            return;
        }
        g.set_state(gtk::EventSequenceState::Claimed);
        let pop = gtk::Popover::new();
        pop.set_parent(&area);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
        append_clipboard(&u, &menu, &pop, &path);
        let u = u.clone();
        menu_item(
            &menu,
            &pop,
            "folder-new-symbolic",
            "Nova pasta…",
            move || {
                folder_dialog(&u, path.clone(), FolderAction::Create);
            },
        );
        pop.set_child(Some(&menu));
        pop.connect_closed(|p| {
            if p.parent().is_some() {
                p.unparent();
            }
        });
        pop.popup();
    });
    area.add_controller(gesture);
}

pub(super) fn folder_menu(
    ui: &Ui,
    menu: &gtk::Box,
    pop: &gtk::Popover,
    path: &Path,
    library_root: bool,
) {
    menu_separator(menu);
    append_clipboard(ui, menu, pop, path);
    for (icon, title, action) in [
        ("folder-new-symbolic", "Nova pasta…", FolderAction::Create),
        ("document-edit-symbolic", "Renomear…", FolderAction::Rename),
        ("folder-move-symbolic", "Mover para…", FolderAction::Move),
    ] {
        if action != FolderAction::Create
            && (library_root || path.parent().is_none() || path == gtk::glib::home_dir())
        {
            continue;
        }
        let (u, path) = (ui.clone(), path.to_path_buf());
        menu_item(menu, pop, icon, title, move || {
            folder_dialog(&u, path.clone(), action)
        });
    }
}

pub(super) fn new_folder(ui: &Ui) {
    if ui.state.borrow().busy {
        return;
    }
    let source = ui.state.borrow().source.clone();
    let parent = match &source {
        Source::Files(p) => Some(p.as_path()),
        _ => source.collection().map(|(_, p)| p),
    };
    if let Some(p) = parent {
        folder_dialog(ui, p.to_path_buf(), FolderAction::Create);
    } else {
        ui.report("Abra uma pasta específica para criar uma subpasta.");
    }
}

fn folder_dialog(ui: &Ui, path: PathBuf, action: FolderAction) {
    let (title, hint, verb) = match action {
        FolderAction::Create => (
            "Nova pasta",
            "A pasta será criada dentro da pasta selecionada.",
            "Criar",
        ),
        FolderAction::Rename => (
            "Renomear pasta",
            "Todo o conteúdo permanece intacto. Raízes de bibliotecas são protegidas.",
            "Renomear",
        ),
        FolderAction::Move => (
            "Mover pasta",
            "Informe a pasta de destino. Todo o conteúdo será movido, sem substituir arquivos. Movimentos entre sistemas de arquivos não são permitidos.",
            "Mover",
        ),
    };
    let dialog = adw::AlertDialog::new(Some(title), Some(hint));
    let entry = gtk::Entry::builder()
        .hexpand(true)
        .activates_default(true)
        .build();
    if action == FolderAction::Rename {
        entry.set_text(&super::name(&path));
    }
    if action == FolderAction::Move {
        entry.set_text(&path.parent().unwrap_or(Path::new("/")).to_string_lossy());
    }
    entry.set_placeholder_text(Some(if action == FolderAction::Move {
        "Caminho absoluto do destino"
    } else {
        "Nome da pasta"
    }));
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("apply", verb);
    dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("apply"));
    dialog.set_close_response("cancel");
    let u = ui.clone();
    let value = entry.clone();
    dialog.connect_response(Some("apply"), move |_, _| {
        let input = value.text().to_string();
        let path = path.clone();
        execute_inner(
            &u,
            if action == FolderAction::Create {
                Completion::Report
            } else {
                Completion::Relocate
            },
            move || {
                let outcome = result((|| {
                    if action == FolderAction::Create {
                        return file_ops::create_folder(&path, &input);
                    }
                    let roots = Library::open()?.roots()?;
                    let (parent, name) = if action == FolderAction::Rename {
                        (
                            path.parent()
                                .ok_or("Pasta sem diretório superior")?
                                .to_path_buf(),
                            input,
                        )
                    } else {
                        (PathBuf::from(input), super::name(&path))
                    };
                    file_ops::relocate_folder(&path, &parent, &name, &roots)
                })());
                Ok(vec![FileResult {
                    source: path,
                    moved: action != FolderAction::Create,
                    outcome,
                }])
            },
        );
    });
    dialog.present(Some(&ui.window));
    entry.grab_focus();
    if action == FolderAction::Rename {
        entry.select_region(0, -1);
    }
}

fn relocated_source(source: &Source, old: &Path, new: &Path) -> Option<Source> {
    match source {
        Source::Files(path) => path
            .strip_prefix(old)
            .ok()
            .map(|suffix| Source::Files(new.join(suffix))),
        Source::LibraryFolder(root, path) => path.strip_prefix(old).ok().map(|suffix| {
            let target = new.join(suffix);
            if target.starts_with(root) {
                Source::within(root, target)
            } else {
                Source::within(
                    root,
                    old.parent()
                        .filter(|p| p.starts_with(root))
                        .unwrap_or(root)
                        .to_path_buf(),
                )
            }
        }),
        _ => None,
    }
}

fn execute(ui: &Ui, task: impl FnOnce() -> super::Outcome<Vec<FileResult>> + Send + 'static) {
    execute_inner(ui, Completion::Report, task);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Completion {
    Report,
    Relocate,
    Paste,
    Drop,
    FolderDrop,
}

fn execute_inner(
    ui: &Ui,
    completion: Completion,
    task: impl FnOnce() -> super::Outcome<Vec<FileResult>> + Send + 'static,
) {
    if ui.state.borrow().busy {
        ui.report("Aguarde a operação atual.");
        return;
    }
    ui.state.borrow_mut().file_operation = true;
    ui.busy(true);
    ui.report("Organizando arquivos…");
    let u = ui.clone();
    work(
        move || {
            let favorites = FAVORITE_PATHS_LOCK
                .lock()
                .map_err(|_| "Operação de favoritos interrompida")?;
            let rows = task()?;
            let mut changed = vec![];
            let mut errors = vec![];
            // Update affected roots immediately, even when automatic monitoring is off.
            let scan = result((|| {
                let mut db = Library::open()?;
                for row in &rows {
                    if row.moved
                        && let Ok(target) = &row.outcome
                        && let Err(e) = db.relocate_favorites(&row.source, target)
                    {
                        errors.push(format!("Favoritos: {e}"));
                    }
                }
                drop(favorites);
                for root in db.roots()? {
                    if !rows.iter().any(|r| {
                        r.outcome
                            .as_ref()
                            .is_ok_and(|p| p.starts_with(&root) || r.source.starts_with(&root))
                    }) {
                        continue;
                    }
                    match db.scan_registered(&root) {
                        Ok(_) => changed.push(root),
                        Err(e) => errors.push(format!("{}: {e}", super::name(&root))),
                    }
                }
                Ok(())
            })());
            if let Err(e) = scan {
                errors.push(e);
            }
            Ok((rows, changed, errors))
        },
        move |out| {
            u.state.borrow_mut().file_operation = false;
            u.busy(false);
            let (rows, changed, errors) = match out {
                Ok(v) => v,
                Err(e) => {
                    let d = adw::AlertDialog::new(Some("Operação não concluída"), Some(&e));
                    d.add_response("close", "Fechar");
                    d.present(Some(&u.window));
                    return;
                }
            };
            if completion == Completion::Paste {
                let mut state = u.state.borrow_mut();
                if let Some(c) = state.clipboard.as_mut()
                    && matches!(c.operation, Operation::Move)
                {
                    c.paths
                        .retain(|p| !rows.iter().any(|r| &r.source == p && r.outcome.is_ok()));
                    if c.paths.is_empty() {
                        state.clipboard = None;
                    }
                }
            } else if matches!(completion, Completion::Relocate | Completion::FolderDrop) {
                let mut state = u.state.borrow_mut();
                for row in &rows {
                    if let Ok(target) = &row.outcome {
                        state
                            .navigation
                            .remap(|s| relocated_source(s, &row.source, target));
                        state.tree_expansions.relocate(&row.source, target);
                        if let Some(c) = state.clipboard.as_mut() {
                            for path in &mut c.paths {
                                if let Ok(suffix) = path.strip_prefix(&row.source) {
                                    *path = target.join(suffix);
                                }
                            }
                        }
                    }
                }
            }
            let success = rows.iter().filter(|r| r.outcome.is_ok()).count();
            let title = format!("{success} de {} arquivos processados", rows.len());
            let source = u.state.borrow().source.clone();
            if success > 0 {
                super::favorites::refresh(&u, false);
                let relocated =
                    if matches!(completion, Completion::Relocate | Completion::FolderDrop) {
                        rows.iter().find_map(|r| {
                            r.outcome
                                .as_ref()
                                .ok()
                                .and_then(|target| relocated_source(&source, &r.source, target))
                        })
                    } else {
                        None
                    };
                if let Some(new) = relocated {
                    u.open_source(new);
                } else {
                    match &source {
                        Source::Files(_) => u.navigate(source),
                        Source::FavoriteFiles => u.open_source(source),
                        _ => super::catalog_monitor::refresh(&u, &changed),
                    }
                }
            }
            if matches!(
                completion,
                Completion::Paste | Completion::Drop | Completion::FolderDrop
            ) && success == rows.len()
                && errors.is_empty()
            {
                u.report(&title);
                return;
            }
            let d = adw::AlertDialog::new(Some(&title), None);
            let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
            for r in &rows {
                let row = label(
                    &format!(
                        "{} · {}",
                        super::name(&r.source),
                        match &r.outcome {
                            Ok(path) => format!("Concluído: {}", path.display()),
                            Err(e) => e.clone(),
                        }
                    ),
                    if r.outcome.is_ok() {
                        "success"
                    } else {
                        "warning"
                    },
                );
                row.set_wrap(true);
                body.append(&row);
            }
            for e in errors {
                let warning = label(&format!("Catálogo: {e}"), "warning");
                warning.set_wrap(true);
                body.append(&warning);
            }
            let scroll = super::scroll(&body);
            scroll.set_max_content_height(300);
            scroll.set_propagate_natural_height(true);
            d.set_extra_child(Some(&scroll));
            d.add_response("close", "Fechar");
            d.present(Some(&u.window));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_drag_rejects_self_descendants_and_current_parent() {
        let drag = DesignDrag::Folder(PathBuf::from("/library/a"));
        assert!(!drag.can_drop(Path::new("/library")));
        assert!(!drag.can_drop(Path::new("/library/a")));
        assert!(!drag.can_drop(Path::new("/library/a/sub")));
        assert!(drag.can_drop(Path::new("/library/b")));
    }

    #[test]
    fn folder_drop_ignores_files_already_in_destination() {
        let folder = Path::new("/library/dest");
        let local = folder.join("a.pes");
        let other = PathBuf::from("/library/b.pes");
        assert!(!can_move(&[], folder));
        assert!(!can_move(std::slice::from_ref(&local), folder));
        assert!(can_move(&[local, other], folder));
    }

    #[test]
    fn moved_folder_preserves_navigation_without_leaving_library_scope() {
        let root = Path::new("/library");
        let old = root.join("old");
        let inside = Source::LibraryFolder(root.to_path_buf(), old.join("nested"));
        assert!(
            relocated_source(&inside, &old, &root.join("new"))
                == Some(Source::LibraryFolder(
                    root.to_path_buf(),
                    root.join("new/nested")
                ))
        );
        assert!(
            relocated_source(&inside, &old, Path::new("/outside/new"))
                == Some(Source::Fixed(Some(root.to_path_buf())))
        );
        assert!(
            relocated_source(
                &Source::Files(old.join("nested")),
                &old,
                Path::new("/outside/new")
            ) == Some(Source::Files(PathBuf::from("/outside/new/nested")))
        );
    }
}
