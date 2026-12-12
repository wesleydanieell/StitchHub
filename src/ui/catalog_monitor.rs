use super::{Source, Ui, clear, name, result, work};
use crate::library::Library;
use adw::prelude::*;
use gtk::glib;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

pub(super) fn start(ui: &Ui) {
    let running = Rc::new(Cell::new(false));
    let last_errors = Rc::new(RefCell::new(Vec::<String>::new()));
    let u = ui.clone();
    glib::timeout_add_local(Duration::from_secs(15), move || {
        if !u.window.is_visible() {
            return glib::ControlFlow::Break;
        }
        {
            let state = u.state.borrow();
            if !state.preferences.auto_monitor
                || u.file_drag_active.get()
                || state.busy
                || !state.indexing.is_empty()
                || running.get()
            {
                return glib::ControlFlow::Continue;
            }
        }
        running.set(true);
        let running = running.clone();
        let errors = last_errors.clone();
        let u = u.clone();
        work(
            || {
                result((|| {
                    let mut db = Library::open()?;
                    let mut changed = vec![];
                    let mut errors = vec![];
                    for root in db.roots()? {
                        let scan = db.needs_scan(&root).and_then(|needed| {
                            if needed {
                                db.scan_registered(&root).map(|scan| scan.changed())
                            } else {
                                Ok(false)
                            }
                        });
                        match scan {
                            Ok(true) => changed.push(root),
                            Ok(false) => {}
                            Err(e) => errors.push(format!("{}: {e}", name(&root))),
                        }
                    }
                    Ok((changed, errors))
                })())
            },
            move |out| {
                running.set(false);
                if !u.window.is_visible() {
                    return;
                }
                match out {
                    Ok((changed, errors_now)) => {
                        if *errors.borrow() != errors_now {
                            if !errors_now.is_empty() {
                                u.report(&format!(
                                    "Bibliotecas indisponíveis ou alteradas durante a leitura: {}",
                                    errors_now.join("; ")
                                ));
                            } else {
                                u.report("Monitoramento das bibliotecas restabelecido");
                            }
                            *errors.borrow_mut() = errors_now;
                        }
                        if !changed.is_empty() {
                            refresh(&u, &changed);
                        }
                    }
                    Err(e) => u.report(&format!("Monitoramento: {e}")),
                }
            },
        );
        glib::ControlFlow::Continue
    });
}

pub(super) fn refresh(ui: &Ui, changed: &[PathBuf]) {
    if ui.file_drag_active.get() {
        let u = ui.clone();
        let changed = changed.to_vec();
        glib::timeout_add_local_once(Duration::from_millis(150), move || {
            if u.window.is_visible() {
                refresh(&u, &changed);
            }
        });
        return;
    }
    let (source, generation) = {
        let s = ui.state.borrow();
        let affected = match &s.source {
            Source::Fixed(None) => true,
            source => source
                .collection()
                .is_some_and(|(root, _)| changed.iter().any(|p| p == root)),
        };
        if !affected || !s.indexing.is_empty() {
            return;
        }
        (s.source.clone(), s.generation)
    };
    let task = source.clone();
    let changed = changed.to_vec();
    let u = ui.clone();
    work(
        move || {
            result((|| {
                let db = Library::open()?;
                let entries = if let Some((root, folder)) = task.collection() {
                    db.entries_at(Some(root), Some(folder))?
                } else {
                    db.entries(None)?
                };
                Ok((entries, db.collections()?))
            })())
        },
        move |out| {
            if u.state.borrow().generation != generation {
                return;
            }
            if u.file_drag_active.get() {
                refresh(&u, &changed);
                return;
            }
            match out {
                Ok((entries, collections)) => {
                    if u.state.borrow().entries != entries {
                        let selected = u.selected();
                        u.state.borrow_mut().entries = entries;
                        u.render_with_selection(selected);
                    }
                    // New/removed subfolders are reflected in the visible tree.
                    clear(&u.folders);
                    u.library_navigation();
                    u.collections_heading(!collections.is_empty());
                    for collection in collections {
                        u.library_tree(collection, source.collection());
                    }
                    u.report("Bibliotecas atualizadas automaticamente");
                }
                Err(e) => u.report(&e),
            }
        },
    );
}
