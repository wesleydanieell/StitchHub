use super::{Source, Ui, label, result, work};
use crate::{
    file_ops::{self, FileResult, Operation},
    library::Library,
};
use adw::prelude::*;
use gtk::gio;
use std::path::{Path, PathBuf};

pub(super) fn append(ui: &Ui, menu: &gtk::Box, pop: &gtk::Popover, paths: Vec<PathBuf>) {
    menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    if paths.len() == 1 {
        let button = gtk::Button::with_label("Renomear…");
        button.add_css_class("flat");
        let (u, p, source) = (ui.clone(), pop.clone(), paths[0].clone());
        button.connect_clicked(move |_| {
            p.popdown();
            rename(&u, source.clone());
        });
        menu.append(&button);
    }
    for (op, title) in [
        (Operation::Copy, "Copiar para…"),
        (Operation::Move, "Mover para…"),
    ] {
        let button = gtk::Button::with_label(title);
        button.add_css_class("flat");
        let (u, p, paths) = (ui.clone(), pop.clone(), paths.clone());
        button.connect_clicked(move |_| {
            p.popdown();
            choose(&u, op, paths.clone());
        });
        menu.append(&button);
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

pub(super) fn folder_menu(
    ui: &Ui,
    menu: &gtk::Box,
    pop: &gtk::Popover,
    path: &Path,
    library_root: bool,
) {
    for (title, action) in [
        ("Nova pasta…", FolderAction::Create),
        ("Renomear pasta…", FolderAction::Rename),
        ("Mover pasta para…", FolderAction::Move),
    ] {
        if action != FolderAction::Create
            && (library_root || path == Path::new("/") || path == gtk::glib::home_dir())
        {
            continue;
        }
        let button = gtk::Button::with_label(title);
        button.add_css_class("flat");
        let (u, p, path) = (ui.clone(), pop.clone(), path.to_path_buf());
        button.connect_clicked(move |_| {
            p.popdown();
            folder_dialog(&u, path.clone(), action);
        });
        menu.append(&button);
    }
}

pub(super) fn new_folder(ui: &Ui) {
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
        execute_inner(&u, action != FolderAction::Create, move || {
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
                outcome,
            }])
        });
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
    execute_inner(ui, false, task);
}

fn execute_inner(
    ui: &Ui,
    relocate: bool,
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
            let rows = task()?;
            let mut changed = vec![];
            let mut errors = vec![];
            // Update affected roots immediately, even when automatic monitoring is off.
            let scan = result((|| {
                let mut db = Library::open()?;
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
            let success = rows.iter().filter(|r| r.outcome.is_ok()).count();
            let title = format!("{success} de {} arquivos processados", rows.len());
            let source = u.state.borrow().source.clone();
            if success > 0 {
                let relocated = if relocate {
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
                    u.navigate(new);
                } else {
                    match &source {
                        Source::Files(_) => u.navigate(source),
                        _ => super::catalog_monitor::refresh(&u, &changed),
                    }
                }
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
