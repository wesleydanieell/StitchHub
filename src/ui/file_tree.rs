use super::{Source, Ui, label, name, result, work};
use crate::library::Collection;
use adw::prelude::*;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

// Scope expansions by library root, or None for the filesystem tree.
#[derive(Default)]
pub(super) struct Expansions {
    paths: VecDeque<(Option<PathBuf>, PathBuf)>,
}

impl Expansions {
    fn contains(&self, scope: Option<&Path>, path: &Path) -> bool {
        self.paths
            .iter()
            .any(|(root, p)| root.as_deref() == scope && p == path)
    }

    fn set(&mut self, scope: Option<&Path>, path: &Path, expanded: bool) {
        self.paths
            .retain(|(root, p)| root.as_deref() != scope || p != path);
        if expanded {
            self.paths
                .push_back((scope.map(Path::to_path_buf), path.to_path_buf()));
            if self.paths.len() > 256 {
                self.paths.pop_front();
            }
        }
    }

    pub(super) fn relocate(&mut self, from: &Path, to: &Path) {
        self.paths.retain_mut(|(root, path)| {
            if let Ok(suffix) = path.strip_prefix(from) {
                let next = to.join(suffix);
                if root.as_ref().is_some_and(|r| !next.starts_with(r)) {
                    return false;
                }
                *path = next;
            }
            true
        });
    }
}

#[derive(Debug)]
struct Node {
    path: PathBuf,
    directory: bool,
}

fn children(
    path: &Path,
    show_files: bool,
    show_hidden: bool,
    current: &Path,
) -> std::io::Result<Vec<Node>> {
    let mut nodes = Vec::new();
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if !show_hidden
            && entry.file_name().to_string_lossy().starts_with(".")
            && !current.starts_with(entry.path())
        {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() || show_files && kind.is_file() && crate::library::supported(&entry.path())
        {
            nodes.push(Node {
                path: entry.path(),
                directory: kind.is_dir(),
            });
        }
    }
    nodes.sort_by_cached_key(|node| (!node.directory, name(&node.path).to_lowercase()));
    Ok(nodes)
}

fn indentation(depth: i32) -> i32 {
    depth.min(8) * 12 + (depth - 8).max(0) * 6
}

fn guides(depth: i32) -> gtk::DrawingArea {
    let gutter = gtk::DrawingArea::new();
    gutter.set_content_width(indentation(depth));
    gutter.set_draw_func(move |widget, cr, _, height| {
        let color = widget.color();
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            0.25,
        );
        cr.set_line_width(1.);
        for level in 0..depth {
            let x = f64::from(indentation(level)) + 3.5;
            cr.move_to(x, 0.);
            cr.line_to(x, f64::from(height));
        }
        let _ = cr.stroke();
    });
    gutter
}

impl Ui {
    pub(super) fn file_tree(&self, current: &Path) {
        // One coherent hierarchy; the current directory is expanded along its full path.
        // Home is the natural root for user files, with filesystem root as an alternative.
        let home = gtk::glib::home_dir();
        let root = if current.starts_with(&home) {
            home.clone()
        } else {
            PathBuf::from("/")
        };
        let other = if root == home {
            PathBuf::from("/")
        } else {
            home.clone()
        };
        let shortcut = gtk::Button::new();
        shortcut.add_css_class("flat");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&gtk::Image::from_icon_name(if other == home {
            "user-home-symbolic"
        } else {
            "drive-harddisk-symbolic"
        }));
        row.append(&label(
            if other == home {
                "Pasta pessoal"
            } else {
                "Sistema de arquivos"
            },
            "",
        ));
        shortcut.set_child(Some(&row));
        let u = self.clone();
        shortcut.connect_clicked(move |_| u.navigate(super::Source::Files(other.clone())));
        self.folders.append(&shortcut);
        self.folders
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        self.folders.append(&self.tree_row(
            Node {
                path: root,
                directory: true,
            },
            current.to_path_buf(),
            0,
            None,
        ));
    }

    pub(super) fn library_tree(&self, collection: Collection, current: Option<(&Path, &Path)>) {
        let path = collection.path.clone();
        let selected = current
            .filter(|(root, _)| *root == path)
            .map(|(_, p)| p.to_path_buf())
            .unwrap_or_default();
        self.folders.append(&self.tree_row(
            Node {
                path,
                directory: true,
            },
            selected,
            0,
            Some(collection),
        ));
    }

    fn tree_row(
        &self,
        node: Node,
        current: PathBuf,
        depth: i32,
        collection: Option<Collection>,
    ) -> gtk::Box {
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        if depth > 0 {
            row.append(&guides(depth));
        }
        row.add_css_class("tree-row");
        let expander = gtk::ToggleButton::builder()
            .icon_name("pan-end-symbolic")
            .tooltip_text("Expandir pasta")
            .build();
        expander.add_css_class("flat");
        expander.add_css_class("tree-expander");
        expander.set_sensitive(node.directory);
        expander.set_opacity(if node.directory { 1. } else { 0. });
        row.append(&expander);
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("tree-button");
        button.set_hexpand(true);
        let text = gtk::Box::new(gtk::Orientation::Horizontal, 7);
        let folder_icon = gtk::Image::from_icon_name(if node.directory {
            "folder-symbolic"
        } else {
            "text-x-generic-symbolic"
        });
        text.append(&folder_icon);
        let home = gtk::glib::home_dir();
        let node_name = name(&node.path);
        let title = label(
            if let Some(c) = collection.as_ref().filter(|c| c.path == node.path) {
                &c.name
            } else if node.path == home {
                "Pasta pessoal"
            } else if node.path == Path::new("/") {
                "Sistema de arquivos"
            } else {
                &node_name
            },
            "",
        );
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_hexpand(true);
        title.set_width_chars(12);
        title.set_max_width_chars(30);
        text.append(&title);
        button.set_child(Some(&text));
        button.set_tooltip_text(Some(&node.path.to_string_lossy()));
        if node.path == current && node.directory {
            button.add_css_class("tree-current");
        }
        let u = self.clone();
        let p = node.path.clone();
        let directory = node.directory;
        let scope = collection.clone();
        button.connect_clicked(move |_| {
            if directory {
                let source = if let Some(c) = &scope {
                    Source::within(&c.path, p.clone())
                } else {
                    Source::Files(p.clone())
                };
                let u = u.clone();
                gtk::glib::idle_add_local_once(move || u.navigate(source));
            } else {
                if let Some(c) = &scope {
                    if let Some(parent) = p.parent() {
                        if !crate::library::supported(&p) {
                            return;
                        }
                        u.state.borrow_mut().pending_file = Some(p.clone());
                        u.navigate(Source::within(&c.path, parent.to_path_buf()));
                    }
                } else {
                    u.select_tree_file(&p);
                }
            }
        });
        if node.directory {
            super::file_actions::folder_drop(self, &button, node.path.clone());
            if !collection.as_ref().is_some_and(|c| c.path == node.path)
                && node.path != Path::new("/")
                && node.path != home
            {
                let drag = gtk::DragSource::builder()
                    .actions(gtk::gdk::DragAction::COPY)
                    .build();
                let (u, path) = (self.clone(), node.path.clone());
                drag.connect_prepare(move |_, _, _| {
                    if u.state.borrow().busy {
                        return None;
                    }
                    Some(super::file_actions::folder_drag_content(&path))
                });
                self.track_file_drag(&drag);
                button.add_controller(drag);
            }
            let internal = collection.is_none();
            let collection = collection.as_ref().filter(|c| c.path == node.path).cloned();
            let path = node.path.clone();
            super::file_actions::attach_menu(self, &button, move |u, menu, pop| {
                super::file_actions::location_actions(u, menu, pop, &path, true);
                if internal && path != Path::new("/") && path != gtk::glib::home_dir() {
                    let u = u.clone();
                    let path = path.clone();
                    super::file_actions::menu_item(
                        menu,
                        pop,
                        "list-add-symbolic",
                        "Adicionar como biblioteca…",
                        move || {
                            u.register_library(path.clone());
                        },
                    );
                }
                super::file_actions::folder_menu(u, menu, pop, &path, collection.is_some());
                if let Some(collection) = collection.as_ref() {
                    super::file_actions::menu_separator(menu);
                    let (export_ui, export_collection) = (u.clone(), collection.clone());
                    super::file_actions::menu_item(
                        menu,
                        pop,
                        "document-save-as-symbolic",
                        "Abrir estúdio do catálogo…",
                        move || {
                            super::library_export::choose(
                                export_ui.window.upcast_ref::<gtk::Window>(),
                                super::library_export::Source::Collection {
                                    root: export_collection.path.clone(),
                                    name: export_collection.name.clone(),
                                },
                            );
                        },
                    );
                    let (rename_ui, collection) = (u.clone(), collection.clone());
                    super::file_actions::menu_item(
                        menu,
                        pop,
                        "document-edit-symbolic",
                        "Renomear…",
                        move || {
                            rename_ui.rename_library(collection.clone());
                        },
                    );
                    let (u, path) = (u.clone(), path.clone());
                    super::file_actions::menu_item(
                        menu,
                        pop,
                        "list-remove-symbolic",
                        "Remover da biblioteca",
                        move || {
                            u.remove_library(path.clone());
                        },
                    );
                }
            });
        }
        if !node.directory {
            let path = node.path.clone();
            super::file_actions::attach_menu(self, &button, move |u, menu, pop| {
                super::file_actions::open_item(u, menu, pop, &path);
                super::file_actions::location_actions(u, menu, pop, &path, false);
                super::file_actions::append(u, menu, pop, vec![path.clone()]);
            });
            let drag = gtk::DragSource::builder()
                .actions(gtk::gdk::DragAction::COPY)
                .build();
            let path = node.path.clone();
            drag.connect_prepare(move |_, _, _| {
                super::file_actions::drag_content(vec![path.clone()])
            });
            self.track_file_drag(&drag);
            button.add_controller(drag);
        }
        row.append(&button);
        outer.append(&row);
        if node.directory {
            let nested = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let reveal = gtk::Revealer::builder()
                .transition_type(gtk::RevealerTransitionType::SlideDown)
                .transition_duration(0)
                .child(&nested)
                .build();
            outer.append(&reveal);
            let u = self.clone();
            let p = node.path.clone();
            let active_path = current.clone();
            let loaded = std::rc::Rc::new(std::cell::Cell::new(false));
            let ready = std::rc::Rc::new(std::cell::Cell::new(false));
            let scope = collection.as_ref().map(|c| c.path.clone());
            let expanded = current.starts_with(&node.path)
                || self
                    .state
                    .borrow()
                    .tree_expansions
                    .contains(scope.as_deref(), &node.path);
            let generation = self.state.borrow().generation;
            expander.connect_toggled(move |b| {
                let active = b.is_active();
                if u.state.borrow().generation != generation {
                    return;
                }
                u.state
                    .borrow_mut()
                    .tree_expansions
                    .set(scope.as_deref(), &p, active);
                // Restored branches appear immediately. Animate only explicit
                // toggles; skip new transitions during a file drag.
                reveal.set_transition_duration(if b.is_mapped() && !u.file_drag_active.get() {
                    150
                } else {
                    0
                });
                if !active || ready.get() {
                    reveal.set_reveal_child(active);
                }
                b.set_tooltip_text(Some(if active {
                    "Recolher pasta"
                } else {
                    "Expandir pasta"
                }));
                b.set_icon_name(if active {
                    "pan-down-symbolic"
                } else {
                    "pan-end-symbolic"
                });
                folder_icon.set_icon_name(Some(if active {
                    "folder-open-symbolic"
                } else {
                    "folder-symbolic"
                }));
                if !active || loaded.replace(true) {
                    return;
                }
                let path = p.clone();
                let pref = u.state.borrow().preferences.clone();
                let u = u.clone();
                let nested = nested.clone();
                let reveal = reveal.clone();
                let expander = b.downgrade();
                let ready = ready.clone();
                let current = active_path.clone();
                let collection = collection.clone();
                work(
                    {
                        let current = current.clone();
                        move || {
                            result(
                                children(&path, pref.show_files, pref.show_hidden, &current)
                                    .map_err(Into::into),
                            )
                        }
                    },
                    move |r| {
                        // A detached row may finish loading after navigation or refresh.
                        if nested.root().is_none() || u.state.borrow().generation != generation {
                            return;
                        }
                        match r {
                            Ok(nodes) => {
                                for node in nodes {
                                    nested.append(&u.tree_row(
                                        node,
                                        current.clone(),
                                        depth + 1,
                                        collection.clone(),
                                    ));
                                }
                            }
                            Err(e) => {
                                let msg = label("Pasta inacessível", "dim-label");
                                msg.set_margin_start(indentation(depth + 1) + 24);
                                msg.set_tooltip_text(Some(&e));
                                nested.append(&msg);
                            }
                        }
                        ready.set(true);
                        // Wait for the children before starting the first
                        // reveal; a collapse during loading must win.
                        if expander.upgrade().is_some_and(|b| b.is_active()) {
                            if u.file_drag_active.get() {
                                reveal.set_transition_duration(0);
                            }
                            reveal.set_reveal_child(true);
                        }
                    },
                );
            });
            if expanded {
                expander.set_active(true);
            }
        }
        outer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_rows_keep_distinct_indentation_with_smaller_increments() {
        assert_eq!(indentation(0), 0);
        assert_eq!(indentation(8), 96);
        assert_eq!(indentation(9), 102);
        assert_eq!(indentation(40), 288);
    }

    #[test]
    fn expansions_are_scoped_and_follow_folder_moves() {
        let mut tree = Expansions::default();
        let root = Path::new("/library");
        let old = root.join("a");
        let child = old.join("sub");
        tree.set(Some(root), &old, true);
        tree.set(Some(root), &child, true);
        tree.set(None, &old, true);
        tree.set(Some(root), &old, false);
        assert!(!tree.contains(Some(root), &old));
        assert!(tree.contains(Some(root), &child));
        assert!(tree.contains(None, &old));
        tree.relocate(&old, &root.join("b"));
        assert!(tree.contains(Some(root), &root.join("b/sub")));
        assert!(tree.contains(None, &root.join("b")));
        tree.relocate(&root.join("b"), Path::new("/elsewhere/b"));
        assert!(!tree.contains(Some(root), Path::new("/elsewhere/b/sub")));
        assert!(tree.contains(None, Path::new("/elsewhere/b")));
        for i in 0..300 {
            tree.set(None, &PathBuf::from(format!("/folder-{i}")), true);
        }
        assert_eq!(tree.paths.len(), 256);
    }

    #[test]
    fn tree_shows_directories_by_default() {
        let dir = std::env::temp_dir().join(format!("stitchhub-tree-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join("folder")).unwrap();
        std::fs::write(dir.join("a.pes"), b"x").unwrap();
        std::fs::write(dir.join("a.pxf"), b"x").unwrap();
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        std::fs::create_dir(dir.join(".hidden")).unwrap();
        let only = children(&dir, false, false, &dir).unwrap();
        assert_eq!(only.len(), 1);
        assert!(only[0].directory);
        let all = children(&dir, true, false, &dir).unwrap();
        assert_eq!(all.len(), 3);
        assert!(all[0].directory);
        assert!(!all[1].directory);
        assert_eq!(children(&dir, true, true, &dir).unwrap().len(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
