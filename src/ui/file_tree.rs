use super::{Source, Ui, label, name, result, work};
use crate::library::Collection;
use adw::prelude::*;
use std::path::{Path, PathBuf};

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
    nodes.sort_by(|a, b| {
        b.directory.cmp(&a.directory).then_with(|| {
            name(&a.path)
                .to_lowercase()
                .cmp(&name(&b.path).to_lowercase())
        })
    });
    Ok(nodes)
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
        row.set_margin_start((depth * 12).min(72));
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
                u.navigate(if let Some(c) = &scope {
                    Source::within(&c.path, p.clone())
                } else {
                    Source::Files(p.clone())
                });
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
            let collection = collection.as_ref().filter(|c| c.path == node.path).cloned();
            let gesture = gtk::GestureClick::new();
            gesture.set_button(3);
            gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
            let u = self.clone();
            let path = node.path.clone();
            let anchor = button.downgrade();
            gesture.connect_pressed(|g, _, _, _| {
                g.set_state(gtk::EventSequenceState::Claimed);
            });
            gesture.connect_released(move |_, _, x, y| {
                let Some(anchor) = anchor.upgrade() else {
                    return;
                };
                let pop = gtk::Popover::new();
                pop.set_parent(&anchor);
                pop.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
                let menu = gtk::Box::new(gtk::Orientation::Vertical, 2);
                super::file_actions::folder_menu(&u, &menu, &pop, &path, collection.is_some());
                if let Some(collection) = collection.as_ref() {
                    menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                    let rename = gtk::Button::with_label("Renomear biblioteca");
                    rename.add_css_class("flat");
                    let u_rename = u.clone();
                    let c = collection.clone();
                    let p_rename = pop.clone();
                    rename.connect_clicked(move |_| {
                        p_rename.popdown();
                        u_rename.rename_library(c.clone());
                    });
                    menu.append(&rename);
                    let remove = gtk::Button::with_label("Remover biblioteca");
                    remove.add_css_class("flat");
                    let u = u.clone();
                    let path = path.clone();
                    let p = pop.clone();
                    remove.connect_clicked(move |_| {
                        p.popdown();
                        u.remove_library(path.clone());
                    });
                    menu.append(&remove);
                }
                pop.set_child(Some(&menu));
                pop.connect_closed(|p| p.unparent());
                pop.popup();
            });
            button.add_controller(gesture);
        }
        if !node.directory
            && node
                .path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("pes"))
        {
            let drag = gtk::DragSource::builder()
                .actions(gtk::gdk::DragAction::COPY)
                .build();
            let path = node.path.clone();
            drag.connect_prepare(move |_, _, _| {
                let list = gtk::gdk::FileList::from_array(&[gtk::gio::File::for_path(&path)]);
                Some(gtk::gdk::ContentProvider::for_value(&list.to_value()))
            });
            button.add_controller(drag);
        }
        row.append(&button);
        outer.append(&row);
        let nested = gtk::Box::new(gtk::Orientation::Vertical, 0);
        nested.set_visible(false);
        outer.append(&nested);
        if node.directory {
            let u = self.clone();
            let p = node.path.clone();
            let active_path = current.clone();
            let loaded = std::rc::Rc::new(std::cell::Cell::new(false));
            expander.connect_toggled(move |b| {
                let active = b.is_active();
                nested.set_visible(active);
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
                    move |r| match r {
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
                            msg.set_margin_start(((depth + 1) * 12).min(72) + 24);
                            msg.set_tooltip_text(Some(&e));
                            nested.append(&msg);
                        }
                    },
                );
            });
            if current.starts_with(&node.path) {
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
