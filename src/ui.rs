mod catalog_monitor;
mod color_test;
mod export_batch;
mod favorites;
mod file_actions;
mod file_tree;
mod history;
mod hoop_preview;
mod library_export;
mod machine_panel;
mod navigation;
mod planning_settings;
mod preferences;
mod queue_drag;
mod rotation_warning;
mod rubberband;
mod simulation;
mod step_export;
mod thumbnails;
mod viewport;
use crate::{
    library::{self, Entry, Library},
    queue::{self, JobView, Queue},
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use machine_panel::MachinePanel;
use preferences::Preferences;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};

type Outcome<T> = Result<T, String>;
fn result<T>(r: Result<T, Box<dyn std::error::Error>>) -> Outcome<T> {
    r.map_err(|e| e.to_string())
}
fn work<T: Send + 'static>(
    task: impl FnOnce() -> Outcome<T> + Send + 'static,
    done: impl FnOnce(Outcome<T>) + 'static,
) {
    glib::spawn_future_local(async move {
        let value = gio::spawn_blocking(task)
            .await
            .unwrap_or_else(|_| Err("A operação foi interrompida".into()));
        done(value);
    });
}
fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    if !class.is_empty() {
        l.add_css_class(class);
    }
    l
}
fn sidebar_heading(text: &str) -> gtk::Label {
    let heading = label(text, "heading");
    heading.add_css_class("dim-label");
    heading.set_margin_top(10);
    heading.set_margin_start(6);
    heading.set_margin_bottom(2);
    heading
}
fn icon(name: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(name);
    b.set_tooltip_text(Some(tip));
    b.update_property(&[gtk::accessible::Property::Label(tip)]);
    b
}
// Libadwaita follows gtk-enable-animations and finishes immediately
// for unmapped widgets. Keep the target weak so an animation cannot
// keep an obsolete card or preview alive.
fn fade_in(widget: &impl IsA<gtk::Widget>) -> adw::TimedAnimation {
    let weak = widget.as_ref().downgrade();
    let target = adw::CallbackAnimationTarget::new(move |opacity| {
        if let Some(widget) = weak.upgrade() {
            widget.set_opacity(opacity);
        }
    });
    let animation = adw::TimedAnimation::new(widget, 0., 1., 140, target);
    widget.set_opacity(0.);
    animation.play();
    animation
}

fn scroll(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build()
}
fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}
fn job_status(state: &str) -> &str {
    match state {
        "pending" => "Pendente",
        "sending" => "Enviando",
        "confirmed" | "operator-confirmed" => "Recebido",
        "failed" => "Falha",
        "acknowledged" => "Verificar",
        "uncertain" => "Incerto",
        _ => state,
    }
}
fn picture(svg: Option<&str>, size: i32) -> gtk::Picture {
    let picture = gtk::Picture::builder()
        .width_request(size)
        .height_request(size)
        .can_shrink(true)
        .content_fit(gtk::ContentFit::Contain)
        .build();
    if let Some(pixels) = svg.and_then(|svg| thumbnails::rasterize(svg, size)) {
        picture.set_paintable(Some(&pixels.texture()));
    }
    picture
}
#[derive(Clone, PartialEq, Eq)]
enum Source {
    Files(PathBuf),
    Fixed(Option<PathBuf>),
    FavoriteFiles,
    LibraryFolder(PathBuf, PathBuf),
}
impl Source {
    fn collection(&self) -> Option<(&Path, &Path)> {
        match self {
            Self::Fixed(Some(root)) => Some((root, root)),
            Self::LibraryFolder(root, folder) => Some((root, folder)),
            _ => None,
        }
    }
    fn within(root: &Path, folder: PathBuf) -> Self {
        if root == folder {
            Self::Fixed(Some(folder))
        } else {
            Self::LibraryFolder(root.to_path_buf(), folder)
        }
    }
}
struct State {
    source: Source,
    navigation: navigation::History,
    tree_expansions: file_tree::Expansions,
    clipboard: Option<file_actions::Clipboard>,
    favorites: Vec<library::Favorite>,
    entries: Vec<Entry>,
    shown: Vec<usize>,
    generation: u64,
    busy: bool,
    file_operation: bool,
    list: bool,
    thumbnail: i32,
    sort: u32,
    jobs: Vec<i64>,
    job_details: HashMap<i64, hoop_preview::SelectionItem>,
    pending_jobs: usize,
    pending_ids: HashSet<i64>,
    job_indicators: HashMap<i64, (gtk::Image, gtk::Label)>,
    blocked: bool,
    batch_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    last_folder: PathBuf,
    preferences: Preferences,
    pending_file: Option<PathBuf>,
    indexing: HashSet<PathBuf>,
    live_folder: bool,
}
#[derive(Clone)]
struct Ui {
    window: adw::ApplicationWindow,
    state: Rc<RefCell<State>>,
    folders: gtk::Box,
    favorite_panel: gtk::Box,
    favorite_request: Rc<std::cell::Cell<u64>>,
    grid: gtk::GridView,
    grid_model: gio::ListStore,
    grid_selection: gtk::MultiSelection,
    thumbnails: Rc<RefCell<thumbnails::Thumbnails>>,
    search: gtk::SearchEntry,
    heading: gtk::Label,
    status: gtk::Label,
    toasts: adw::ToastOverlay,
    studio: gtk::Box,
    machines: MachinePanel,
    inspector: hoop_preview::Inspector,
    inspector_toggle: gtk::ToggleButton,
    inspector_queue: Rc<std::cell::Cell<bool>>,
    rebuilding_inspector_source: Rc<std::cell::Cell<bool>>,
    selection_update: Rc<RefCell<Option<glib::SourceId>>>,
    file_drag_active: Rc<std::cell::Cell<bool>>,
    pathbar: gtk::Entry,
    breadcrumbs: gtk::Box,
    path_stack: gtk::Stack,
    tray: gtk::FlowBox,
    queue_stack: gtk::Stack,
    queue_area: gtk::Box,
    queue_buttons: [gtk::Button; 3],
    queue_title: gtk::Label,
    count: gtk::Label,
    add: gtk::Button,
    send: gtk::Button,
    send_selected: gtk::Button,
    change_destination: gtk::Button,
    batch_progress: gtk::ProgressBar,
    stop_batch: gtk::Button,
    files: gtk::ToggleButton,
    fixed: gtk::ToggleButton,
    parent: gtk::Button,
    back: gtk::Button,
    forward: gtk::Button,
    switching_mode: Rc<std::cell::Cell<bool>>,
    pin: gtk::Button,
    refresh: gtk::Button,
    choose: gtk::Button,
}
impl Ui {
    fn report(&self, text: &str) {
        self.status.set_text(text);
    }
    pub(super) fn open_studio(&self, source: library_export::Source) {
        if self.state.borrow().busy {
            self.report("Aguarde a operação atual antes de abrir o estúdio.");
            return;
        }
        library_export::open(self, source);
    }
    fn transfer_toast(&self, message: &str, symbol: &str, class: &str, timeout: u32) {
        let toast = adw::Toast::new(message);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let indicator = gtk::Image::from_icon_name(symbol);
        indicator.add_css_class(class);
        content.append(&indicator);
        content.append(&label(message, "heading"));
        toast.set_custom_title(Some(&content));
        toast.set_timeout(timeout);
        self.toasts.add_toast(toast);
    }
    fn navigate(&self, source: Source) {
        {
            let mut state = self.state.borrow_mut();
            let current = state.source.clone();
            state.navigation.visit(&current, &source);
        }
        self.open_source(source);
    }
    fn history_step(&self, backwards: bool) {
        let next = {
            let mut state = self.state.borrow_mut();
            let current = state.source.clone();
            state.navigation.step(&current, backwards)
        };
        if let Some(next) = next {
            self.open_source(next);
        }
    }
    fn open_source(&self, source: Source) {
        // Do not destroy a focused descendant of a scrolled tree or grid.
        if gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|w| {
            w.is_ancestor(&self.folders)
                || w.is_ancestor(&self.breadcrumbs)
                || w.is_ancestor(&self.grid)
        }) {
            gtk::prelude::GtkWindowExt::set_focus(&self.window, None::<&gtk::Widget>);
        }
        let (generation, task_source) = {
            let mut state = self.state.borrow_mut();
            if let Source::Files(p) = &source {
                state.last_folder = p.clone();
            }
            state.source = source.clone();
            state.generation += 1;
            state.entries.clear();
            state.shown.clear();
            (state.generation, source)
        };
        self.back
            .set_sensitive(self.state.borrow().navigation.can_back());
        self.forward
            .set_sensitive(self.state.borrow().navigation.can_forward());
        self.switching_mode.set(true);
        if matches!(task_source, Source::Files(_)) {
            self.files.set_active(true);
        } else {
            self.fixed.set_active(true);
        }
        self.switching_mode.set(false);
        self.render();
        clear(&self.folders);
        self.heading.set_text(match &task_source {
            Source::Files(_) => "Explorar arquivos",
            Source::Fixed(Some(p)) | Source::LibraryFolder(_, p) => p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Biblioteca"),
            Source::Fixed(None) => "Todas as matrizes",
            Source::FavoriteFiles => "Matrizes favoritas",
        });
        let is_files = matches!(task_source, Source::Files(_));
        self.path_stack
            .set_visible(is_files || task_source.collection().is_some());
        if let Source::Files(p) = &task_source {
            self.pathbar.set_text(&p.to_string_lossy());
            self.update_breadcrumbs(p);
            self.path_stack.set_visible_child_name("crumbs");
        }
        self.parent
            .set_visible(is_files || task_source.collection().is_some());
        self.pin.set_visible(is_files);
        self.choose.set_hexpand(!is_files);
        if is_files {
            self.choose.remove_css_class("flat");
            self.choose.set_icon_name("folder-open-symbolic");
            self.choose.set_tooltip_text(Some("Escolher pasta"));
        } else {
            self.choose.add_css_class("flat");
            let add = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            add.append(&gtk::Image::from_icon_name("list-add-symbolic"));
            add.append(&label("Adicionar biblioteca", ""));
            self.choose.set_child(Some(&add));
            self.choose
                .set_tooltip_text(Some("Adicionar uma pasta como biblioteca"));
        }
        self.report("Carregando matrizes…");
        favorites::refresh(self, false);
        if let Source::Files(current) = &task_source {
            self.file_tree(current);
        } else {
            self.library_navigation();
            let ui = self.clone();
            let source = task_source.clone();
            work(
                || result(Library::open().and_then(|db| db.collections())),
                move |out| {
                    if ui.state.borrow().generation != generation {
                        return;
                    }
                    match out {
                        Ok(collections) => {
                            let current = source.collection();
                            if let Some((root, folder)) = current {
                                let title = collections
                                    .iter()
                                    .find(|c| c.path == root)
                                    .map(|c| c.name.clone())
                                    .unwrap_or_else(|| name(root));
                                ui.heading.set_text(if folder == root {
                                    &title
                                } else {
                                    folder
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("Biblioteca")
                                });
                                ui.pathbar.set_text(&folder.to_string_lossy());
                                ui.update_library_breadcrumbs(root, folder, &title);
                                ui.path_stack.set_visible_child_name("crumbs");
                            }
                            ui.collections_heading(!collections.is_empty());
                            for collection in collections {
                                ui.library_tree(collection, current);
                            }
                        }
                        Err(e) => ui.report(&e),
                    }
                },
            );
        }
        let live = task_source
            .collection()
            .is_some_and(|(root, _)| self.state.borrow().indexing.contains(root));
        self.state.borrow_mut().live_folder = live;
        let ui = self.clone();
        work(
            move || match task_source {
                Source::Files(p) => result(library::browse(&p).map(|(_, entries)| entries)),
                Source::FavoriteFiles => result((|| {
                    Ok(Library::open()?
                        .favorites()?
                        .into_iter()
                        .filter(|item| !item.directory && item.path.is_file())
                        .map(|item| Entry::read(item.path))
                        .collect())
                })()),
                source => result((|| {
                    if let Some((root, folder)) = source.collection() {
                        if live {
                            Ok(library::browse(folder)?.1)
                        } else {
                            Library::open()?.entries_at(Some(root), Some(folder))
                        }
                    } else {
                        Library::open()?.entries(None)
                    }
                })()),
            },
            move |out| {
                if ui.state.borrow().generation != generation {
                    return;
                }
                match out {
                    Ok(entries) => {
                        ui.state.borrow_mut().entries = entries;
                        ui.render();
                        let pending = ui.state.borrow_mut().pending_file.take();
                        if let Some(path) = pending {
                            ui.highlight_file(&path);
                        }
                        ui.report_indexing();
                    }
                    Err(e) => ui.report(&e),
                }
            },
        );
    }

    fn report_indexing(&self) {
        let state = self.state.borrow();
        let relevant = match &state.source {
            Source::Fixed(None) => !state.indexing.is_empty(),
            source => source
                .collection()
                .is_some_and(|(root, _)| state.indexing.contains(root)),
        };
        self.report(if relevant {
            "Indexando bibliotecas… Você já pode navegar."
        } else {
            "Pronto"
        });
    }
    fn index_libraries(&self, paths: Vec<PathBuf>) {
        let paths = {
            let mut state = self.state.borrow_mut();
            paths
                .into_iter()
                .filter(|path| state.indexing.insert(path.clone()))
                .collect::<Vec<_>>()
        };
        if paths.is_empty() {
            return;
        }
        self.report_indexing();
        let u = self.clone();
        let finished = paths.clone();
        work(
            move || {
                result((|| {
                    let mut db = Library::open()?;
                    let mut failures = vec![];
                    let mut changed = vec![];
                    for path in paths {
                        match db.scan_registered(&path) {
                            Ok(scan) if scan.changed() => changed.push(path),
                            Ok(_) => {}
                            Err(e) => failures.push(format!("{}: {e}", name(&path))),
                        }
                    }
                    if let Err(e) = db.compact_legacy_previews() {
                        failures.push(format!("Compactação do catálogo: {e}"));
                    }
                    Ok((failures, changed))
                })())
            },
            move |r| {
                {
                    let mut s = u.state.borrow_mut();
                    for path in &finished {
                        s.indexing.remove(path);
                    }
                }
                let source = u.state.borrow().source.clone();
                let affected = matches!(source, Source::Fixed(None))
                    || source
                        .collection()
                        .is_some_and(|(root, _)| finished.iter().any(|p| p == root));
                if affected {
                    let changed = r.as_ref().is_ok_and(|(_, changed)| match &source {
                        Source::Fixed(None) => !changed.is_empty(),
                        _ => source
                            .collection()
                            .is_some_and(|(root, _)| changed.iter().any(|p| p == root)),
                    });
                    // An unchanged scan must not rebuild the current view again.
                    if changed
                        && (matches!(source, Source::Fixed(None)) || !u.state.borrow().live_folder)
                    {
                        u.navigate(source);
                    } else {
                        u.report_indexing();
                    }
                }
                match r {
                    Ok((errors, _)) if !errors.is_empty() => {
                        u.report(&format!("Indexação incompleta: {}", errors.join("; ")))
                    }
                    Err(e) => u.report(&e),
                    _ => {}
                }
            },
        );
    }
    fn update_breadcrumbs(&self, path: &Path) {
        clear(&self.breadcrumbs);
        let home = glib::home_dir();
        let root = if path.starts_with(&home) {
            home.clone()
        } else {
            path.ancestors()
                .last()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| path.to_path_buf())
        };
        let mut parts = path
            .ancestors()
            .take_while(|p| p.starts_with(&root))
            .map(Path::to_path_buf)
            .collect::<Vec<_>>();
        parts.reverse();

        for (i, p) in parts.into_iter().enumerate() {
            if i > 0 {
                self.breadcrumbs
                    .append(&gtk::Image::from_icon_name("go-next-symbolic"));
            }
            let part_name = name(&p);
            let button = gtk::Button::with_label(if p == home {
                "Pasta pessoal"
            } else {
                &part_name
            });
            button.add_css_class("flat");
            button.add_css_class("breadcrumb");
            button.set_tooltip_text(Some(&p.to_string_lossy()));
            let u = self.clone();
            button.connect_clicked(move |_| u.navigate(Source::Files(p.clone())));
            self.breadcrumbs.append(&button);
        }
    }
    fn edit_path(&self) {
        if self.path_stack.is_visible() {
            self.path_stack.set_visible_child_name("entry");
            self.pathbar.grab_focus();
            self.pathbar.select_region(0, -1);
        }
    }
    fn select_tree_file(&self, path: &Path) {
        if !library::supported(path) {
            return;
        }
        let Some(parent) = path.parent() else {
            return;
        };
        let source = self.state.borrow().source.clone();
        let same = match &source {
            Source::Files(p) => p == parent,
            _ => source
                .collection()
                .is_some_and(|(_, folder)| folder == parent),
        };
        if same {
            self.highlight_file(path);
        } else {
            self.state.borrow_mut().pending_file = Some(path.to_path_buf());
            self.navigate(Source::Files(parent.to_path_buf()));
        }
    }
    fn highlight_file(&self, path: &Path) {
        self.search.set_text("");
        self.render();
        let index = {
            let state = self.state.borrow();
            state
                .shown
                .iter()
                .position(|&i| state.entries[i].path == path)
        };
        if let Some(i) = index {
            self.grid_selection.select_item(i as u32, false);
            let _ = self
                .grid
                .activate_action("list.scroll-to-item", Some(&(i as u32).to_variant()));
            self.grid.grab_focus();
        }
    }
    fn zoom(&self, delta: i32) {
        let changed = {
            let mut s = self.state.borrow_mut();
            let next = (s.thumbnail + delta).clamp(88, 264);
            let changed = next != s.thumbnail;
            s.thumbnail = next;
            changed && !s.list
        };
        if changed {
            self.render();
        }
    }
    fn settings(&self) {
        let dialog = adw::PreferencesDialog::new();
        let page = adw::PreferencesPage::builder()
            .title("Geral")
            .icon_name("preferences-system-symbolic")
            .build();
        let group = adw::PreferencesGroup::builder().title("Navegação").build();
        let toggle = adw::SwitchRow::builder()
            .title("Mostrar arquivos na árvore")
            .subtitle("Mostra matrizes de bordado além das pastas.")
            .active(self.state.borrow().preferences.show_files)
            .build();
        let u = self.clone();
        toggle.connect_active_notify(move |row| {
            let mut pref = u.state.borrow().preferences.clone();
            pref.show_files = row.is_active();
            match pref.save() {
                Ok(()) => {
                    u.state.borrow_mut().preferences = pref;
                    let source = u.state.borrow().source.clone();
                    u.navigate(source);
                }
                Err(e) => u.report(&e.to_string()),
            }
        });
        group.add(&toggle);
        let hidden = adw::SwitchRow::builder()
            .title("Mostrar itens ocultos")
            .subtitle("Inclui arquivos e pastas com nomes iniciados por ponto.")
            .active(self.state.borrow().preferences.show_hidden)
            .build();
        let u = self.clone();
        hidden.connect_active_notify(move |row| {
            let mut pref = u.state.borrow().preferences.clone();
            pref.show_hidden = row.is_active();
            match pref.save() {
                Ok(()) => {
                    u.state.borrow_mut().preferences = pref;
                    let source = u.state.borrow().source.clone();
                    u.navigate(source);
                }
                Err(e) => u.report(&e.to_string()),
            }
        });
        group.add(&hidden);
        page.add(&group);
        let libraries = adw::PreferencesGroup::builder()
            .title("Bibliotecas")
            .build();
        let auto = adw::SwitchRow::builder()
            .title("Monitorar alterações automaticamente")
            .subtitle("Verifica arquivos das bibliotecas em segundo plano a cada 15 segundos.")
            .active(self.state.borrow().preferences.auto_monitor)
            .build();
        let u = self.clone();
        auto.connect_active_notify(move |row| {
            let mut pref = u.state.borrow().preferences.clone();
            pref.auto_monitor = row.is_active();
            match pref.save() {
                Ok(()) => u.state.borrow_mut().preferences = pref,
                Err(e) => u.report(&e.to_string()),
            }
        });
        libraries.add(&auto);
        page.add(&libraries);
        page.add(&file_actions::application_settings(self));
        page.add(&planning_settings::group(self));
        let shortcuts = adw::PreferencesGroup::builder().title("Atalhos").build();
        for (title, key) in [
            ("Zoom das miniaturas", "Ctrl + rolagem / Ctrl + + ou −"),
            ("Selecionar tudo", "Ctrl + A"),
            ("Editar caminho", "Ctrl + L"),
            ("Pesquisar", "Ctrl + F"),
            ("Atualizar", "F5"),
            ("Voltar / avançar", "Alt + ← / →"),
            ("Copiar / recortar / colar matrizes", "Ctrl + C / X / V"),
            ("Renomear", "F2"),
            ("Nova pasta", "Ctrl + Shift + N"),
            ("Adicionar à fila", "Ctrl + Enter"),
        ] {
            let row = adw::ActionRow::builder().title(title).subtitle(key).build();
            shortcuts.add(&row);
        }
        page.add(&shortcuts);
        dialog.add(&page);
        dialog.present(Some(&self.window));
    }
    fn rename_library(&self, collection: library::Collection) {
        let dialog = adw::AlertDialog::new(
            Some("Renomear biblioteca"),
            Some("O nome da pasta e seus arquivos permanecerão intactos."),
        );
        let entry = gtk::Entry::builder()
            .text(&collection.name)
            .placeholder_text("Nome da biblioteca")
            .activates_default(true)
            .build();
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("rename", "Renomear");
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("rename"));
        let d = dialog.downgrade();
        entry.connect_changed(move |e| {
            if let Some(d) = d.upgrade() {
                d.set_response_enabled("rename", !e.text().trim().is_empty());
            }
        });
        let u = self.clone();
        let input = entry.clone();
        dialog.connect_response(Some("rename"), move |_, _| {
            let name = input.text().trim().to_owned();
            let path = collection.path.clone();
            let u = u.clone();
            work(
                move || result(Library::open().and_then(|db| db.rename(&path, &name))),
                move |r| match r {
                    Ok(()) => {
                        let source = u.state.borrow().source.clone();
                        if !matches!(source, Source::Files(_)) {
                            u.navigate(source);
                        }
                    }
                    Err(e) => u.report(&e),
                },
            );
        });
        dialog.present(Some(&self.window));
        entry.grab_focus();
        entry.select_region(0, -1);
    }

    fn remove_library(&self, path: PathBuf) {
        let d = adw::AlertDialog::new(
            Some("Remover biblioteca?"),
            Some(
                "Apenas a biblioteca será removida do catálogo. Os arquivos originais permanecerão na pasta.",
            ),
        );
        d.add_response("cancel", "Cancelar");
        d.add_response("remove", "Remover");
        d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        let u = self.clone();
        d.connect_response(Some("remove"), move |_, _| {
            let u = u.clone();
            let path = path.clone();
            work(
                move || result(Library::open().and_then(|mut db| db.forget(&path))),
                move |r| match r {
                    Ok(()) => u.navigate(Source::Fixed(None)),
                    Err(e) => u.report(&e),
                },
            );
        });
        d.present(Some(&self.window));
    }
    fn update_library_breadcrumbs(&self, root: &Path, folder: &Path, title: &str) {
        clear(&self.breadcrumbs);
        let all = gtk::Button::with_label("Bibliotecas");
        all.add_css_class("flat");
        let u = self.clone();
        all.connect_clicked(move |_| u.navigate(Source::Fixed(None)));
        self.breadcrumbs.append(&all);
        let mut paths = folder
            .ancestors()
            .take_while(|p| p.starts_with(root))
            .map(Path::to_path_buf)
            .collect::<Vec<_>>();
        paths.reverse();
        for path in paths {
            self.breadcrumbs
                .append(&gtk::Image::from_icon_name("go-next-symbolic"));
            let label = if path == root {
                title.to_owned()
            } else {
                name(&path)
            };
            let button = gtk::Button::with_label(&label);
            button.add_css_class("flat");
            button.add_css_class("breadcrumb");
            let u = self.clone();
            let source = Source::within(root, path.clone());
            button.set_tooltip_text(Some(&path.to_string_lossy()));
            button.connect_clicked(move |_| u.navigate(source.clone()));
            self.breadcrumbs.append(&button);
        }
    }
    fn library_navigation(&self) {
        self.folder_button("Todas as matrizes", Source::Fixed(None));
        favorites::render(self);
        self.folders.append(&self.favorite_panel);
    }
    fn collections_heading(&self, visible: bool) {
        if visible {
            self.folders
                .append(&sidebar_heading("Bibliotecas cadastradas"));
        }
    }
    fn folder_button(&self, title: &str, source: Source) {
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("tree-button");
        if matches!(source, Source::Fixed(None))
            && matches!(self.state.borrow().source, Source::Fixed(None))
        {
            button.add_css_class("tree-current");
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&gtk::Image::from_icon_name("view-grid-symbolic"));
        let title = label(title, "");
        title.set_hexpand(true);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        row.append(&title);
        button.set_child(Some(&row));
        let ui = self.clone();
        button.connect_clicked(move |_| ui.navigate(source.clone()));
        self.folders.append(&button);
    }
    fn render(&self) {
        self.render_with_selection(self.selected_files());
    }
    fn render_with_selection(&self, selected: Vec<PathBuf>) {
        self.rebuilding_inspector_source.set(true);
        self.thumbnails.borrow_mut().reset();
        self.grid_selection.unselect_all();
        let query = self.search.text().to_lowercase();
        let mut state = self.state.borrow_mut();
        state.shown = state
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.path.to_string_lossy().to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        let columns = if state.list { 1 } else { 8 };
        let mut shown = std::mem::take(&mut state.shown);
        shown.sort_by(|&a, &b| {
            let (a, b) = (&state.entries[a], &state.entries[b]);
            match state.sort {
                1 => b.stitches.cmp(&a.stitches),
                2 => b.colors.cmp(&a.colors),
                3 => (b.width as u32 * b.height as u32).cmp(&(a.width as u32 * a.height as u32)),
                _ => a.path.cmp(&b.path),
            }
        });
        state.shown = shown;
        let count = state.shown.len();
        let selected: HashSet<_> = selected.into_iter().collect();
        let restore = state
            .shown
            .iter()
            .enumerate()
            .filter_map(|(index, &i)| selected.contains(&state.entries[i].path).then_some(index))
            .collect::<Vec<_>>();
        let rows = state
            .shown
            .iter()
            .map(|&i| glib::BoxedAnyObject::new(i))
            .collect::<Vec<_>>();
        drop(state);
        self.grid.set_max_columns(columns);
        self.grid_model.splice(0, self.grid_model.n_items(), &rows);
        let selected = gtk::Bitset::new_empty();
        for index in restore {
            selected.add(index as u32);
        }
        self.grid_selection
            .set_selection(&selected, &gtk::Bitset::new_range(0, count as u32));
        self.rebuilding_inspector_source.set(false);
        self.sync_inspector();
        self.update_selection_count(count);
    }
    fn open_color_test(&self, window: &gtk::Window, source: color_test::Source) {
        let ui = self.clone();
        color_test::open(window, source, move |path, replaced| {
            let ui = ui.clone();
            work(
                move || {
                    let roots = result(Library::open().and_then(|db| db.roots()))?
                        .into_iter()
                        .filter(|root| path.starts_with(root))
                        .collect::<Vec<_>>();
                    Ok((Entry::read(path), roots))
                },
                move |out| match out {
                    Ok((entry, roots)) => {
                        let selected = ui.selected_files();
                        let message = if replaced {
                            "Cores da matriz atualizadas"
                        } else {
                            "Cópia PES salva"
                        };
                        let mut state = ui.state.borrow_mut();
                        let visible = match &state.source {
                            Source::Files(folder) => entry.path.parent() == Some(folder),
                            Source::Fixed(None) => !roots.is_empty(),
                            Source::FavoriteFiles => {
                                state.favorites.iter().any(|item| item.path == entry.path)
                            }
                            source => source.collection().is_some_and(|(root, folder)| {
                                roots.iter().any(|candidate| candidate == root)
                                    && entry.path.parent() == Some(folder)
                            }),
                        };
                        if visible {
                            if let Some(existing) =
                                state.entries.iter_mut().find(|e| e.path == entry.path)
                            {
                                *existing = entry;
                            } else {
                                state.entries.push(entry);
                            }
                        }
                        drop(state);
                        if visible {
                            ui.render_with_selection(selected);
                        }
                        ui.index_libraries(roots);
                        ui.report(message);
                    }
                    Err(e) => ui.report(&format!(
                        "Matriz salva · não foi possível atualizar a biblioteca: {e}"
                    )),
                },
            );
        });
    }
    fn design_card(&self, e: &Entry, list: bool, thumbnail: i32) -> gtk::Box {
        let state = self.state.borrow();
        let card = gtk::Box::new(
            if list {
                gtk::Orientation::Horizontal
            } else {
                gtk::Orientation::Vertical
            },
            8,
        );
        card.add_css_class("design-card");
        card.set_size_request(if list { 300 } else { thumbnail + 8 }, -1);
        let size = if list { 56 } else { thumbnail };
        if e.has_preview {
            card.append(&self.thumbnails.borrow_mut().add(e, size));
        } else {
            let placeholder = gtk::Box::new(gtk::Orientation::Vertical, 6);
            placeholder.set_size_request(size, size);
            placeholder.set_valign(gtk::Align::Center);
            placeholder.add_css_class("design-placeholder");
            let image = gtk::Image::from_icon_name("text-x-generic-symbolic");
            image.set_pixel_size((size / 3).min(48));
            image.set_halign(gtk::Align::Center);
            placeholder.append(&image);
            let ext = e
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_uppercase();
            let format = label(&ext, "dim-label");
            format.set_xalign(0.5);
            placeholder.append(&format);
            card.append(&placeholder);
        }
        let meta = gtk::Box::new(gtk::Orientation::Vertical, 3);
        let title = label(&name(&e.path), "");
        title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        title.set_max_width_chars(19);
        title.set_tooltip_text(Some(&e.path.to_string_lossy()));
        let file_heading = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        title.set_hexpand(true);
        file_heading.append(&title);
        file_heading.append(&favorites::button(
            self,
            &e.path,
            false,
            state
                .favorites
                .iter()
                .any(|item| !item.directory && item.path == e.path),
        ));
        meta.append(&file_heading);
        if state.source == Source::FavoriteFiles
            && let Some(parent) = e.path.parent()
        {
            let origin = label(&parent.to_string_lossy(), "dim-label");
            origin.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            origin.set_max_width_chars(19);
            origin.set_tooltip_text(Some(&e.path.to_string_lossy()));
            meta.append(&origin);
        }
        let detail = if e.error.is_some() {
            "Arquivo inválido".into()
        } else if !library::preview_supported(&e.path) {
            "Sem prévia".into()
        } else {
            format!(
                "{:.1} × {:.1} mm",
                f64::from(e.width) / 10.,
                f64::from(e.height) / 10.
            )
        };
        meta.append(&label(&detail, "dim-label"));
        if list && e.has_preview {
            meta.append(&label(
                &format!("{} pontos · {} cores", e.stitches, e.colors),
                "dim-label",
            ));
        }
        card.append(&meta);
        let drag = gtk::DragSource::builder()
            .actions(gdk::DragAction::COPY)
            .build();
        let u = self.clone();
        let path = e.path.clone();
        drag.connect_prepare(move |_, _, _| {
            if u.state.borrow().busy {
                return None;
            }
            file_actions::drag_content(u.context_selection(&path))
        });
        self.track_file_drag(&drag);
        card.add_controller(drag);
        {
            let previewable = e.error.is_none() && library::preview_supported(&e.path);
            let path = e.path.clone();
            file_actions::attach_menu(self, &card, move |u, menu, pop| {
                file_actions::open_item(u, menu, pop, &path);
                let selection = u.context_selection(&path);
                if previewable {
                    let target = path.clone();
                    let inspect_ui = u.clone();
                    file_actions::menu_item(
                        menu,
                        pop,
                        "view-preview-symbolic",
                        "Ver matriz",
                        move || {
                            inspect_ui.inspect_path(&target);
                        },
                    );
                    let (u, path) = (u.clone(), path.clone());
                    file_actions::menu_item(
                        menu,
                        pop,
                        "color-select-symbolic",
                        "Testar cores…",
                        move || {
                            u.open_color_test(
                                u.window.upcast_ref::<gtk::Window>(),
                                color_test::Source::File(path.clone()),
                            );
                        },
                    );
                }
                file_actions::location_actions(u, menu, pop, &path, false);
                let batch = selection.len() > 1
                    && selection.iter().any(|p| crate::pes_writer::supported(p));
                file_actions::menu_separator(menu);
                if !selection.is_empty() {
                    let studio_ui = u.clone();
                    let paths = selection.clone();
                    file_actions::menu_item(
                        menu,
                        pop,
                        "document-save-as-symbolic",
                        "Abrir estúdio da seleção…",
                        move || {
                            studio_ui.open_studio(library_export::Source::Paths {
                                title: "Seleção de matrizes".into(),
                                paths: paths.clone(),
                            });
                        },
                    );
                }
                if previewable {
                    let window = u.window.clone().upcast::<gtk::Window>();
                    let target = path.clone();
                    file_actions::menu_item(
                        menu,
                        pop,
                        "document-save-as-symbolic",
                        "Exportar etapas de cor…",
                        move || {
                            step_export::choose(
                                &window,
                                step_export::Source::File(target.clone()),
                                &name(&target),
                            );
                        },
                    );
                }
                if previewable && crate::pes_writer::supported(&path) {
                    let (u, target) = (u.clone(), path.clone());
                    file_actions::menu_item(
                        menu,
                        pop,
                        "document-save-symbolic",
                        "Exportar como PES…",
                        move || {
                            u.export_pes(target.clone());
                        },
                    );
                }
                if batch {
                    let (u, selection) = (u.clone(), selection.clone());
                    file_actions::menu_item(
                        menu,
                        pop,
                        "document-save-symbolic",
                        "Exportar seleção como PES…",
                        move || {
                            export_batch::choose(&u, selection.clone());
                        },
                    );
                }
                file_actions::append(u, menu, pop, selection);
            });
        }
        card
    }
    fn selected_grid_positions(&self) -> Vec<usize> {
        let selected = self.grid_selection.selection();
        (0..selected.size() as u32)
            .map(|i| selected.nth(i) as usize)
            .collect()
    }
    fn update_selection_count(&self, total: usize) {
        let selected = self.grid_selection.selection().size();
        self.count.set_text(&if selected > 0 {
            format!("{selected} de {total} selecionadas")
        } else {
            format!("{total} {}", if total == 1 { "matriz" } else { "matrizes" })
        });
    }

    fn export_catalog(&self) {
        let source = self.state.borrow().source.clone();
        let title = self.heading.text().to_string();
        if self.search.text().is_empty()
            && let Source::Fixed(Some(root)) = source
        {
            self.open_studio(library_export::Source::Collection { root, name: title });
            return;
        }
        let entries = {
            let state = self.state.borrow();
            state
                .shown
                .iter()
                .filter_map(|&index| state.entries.get(index).cloned())
                .collect()
        };
        self.open_studio(library_export::Source::Entries { title, entries });
    }

    fn export_pes(&self, source: PathBuf) {
        let dialog = adw::AlertDialog::new(
            Some("Exportar PES experimental?"),
            Some(
                "A exportação preserva os comandos representáveis e verifica o resultado. Cores ilustrativas da origem também serão exportadas. A compatibilidade com máquinas físicas ainda não foi validada. O original não será alterado e nenhum envio será iniciado.",
            ),
        );
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("export", "Escolher destino");
        dialog.set_response_appearance("export", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let u = self.clone();
        dialog.connect_response(Some("export"), move |_, _| {
            let save = gtk::FileDialog::builder()
                .title("Exportar matriz PES")
                .initial_name(source.with_extension("pes").file_name().unwrap_or_default().to_string_lossy())
                .build();
            if let Some(parent) = source.parent() { save.set_initial_folder(Some(&gio::File::for_path(parent))); }
            let u = u.clone();
            let input = source.clone();
            save.save(Some(&u.window.clone()), gio::Cancellable::NONE, move |out| {
                let Ok(file) = out else { return; };
                let Some(path) = file.path() else { u.report("Escolha um arquivo local."); return; };
                u.report("Convertendo e validando PES…");
                let target = path.clone();
                let u = u.clone();
                work(move || result(crate::pes_writer::convert(&input, &target)), move |out| {
                    match out {
                        Ok(()) => {
                            let current = u.state.borrow().source.clone();
                            if matches!(&current, Source::Files(folder) if path.parent()==Some(folder.as_path())) { u.navigate(current); }
                            u.report(&format!("PES exportado e validado: {}", path.display()));
                        }
                        Err(e) => {
                            u.report("Falha na exportação PES");
                            let dialog = adw::AlertDialog::new(Some("Não foi possível exportar PES"), Some(&e));
                            dialog.add_response("close", "Fechar");
                            dialog.present(Some(&u.window));
                        }
                    }
                });
            });
        });
        dialog.present(Some(&self.window));
    }

    fn context_selection(&self, clicked: &Path) -> Vec<PathBuf> {
        let state = self.state.borrow();
        let paths = self
            .selected_grid_positions()
            .into_iter()
            .filter_map(|i| state.shown.get(i))
            .filter_map(|&i| state.entries.get(i))
            .map(|e| e.path.clone())
            .collect::<Vec<_>>();
        if paths.iter().any(|p| p == clicked) {
            paths
        } else {
            vec![clicked.to_path_buf()]
        }
    }

    fn track_file_drag(&self, drag: &gtk::DragSource) {
        let active = self.file_drag_active.clone();
        drag.connect_drag_begin(move |_, _| active.set(true));
        let u = self.clone();
        drag.connect_drag_end(move |_, _, _| {
            u.file_drag_active.set(false);
            u.schedule_selection_update();
        });
        let u = self.clone();
        drag.connect_drag_cancel(move |_, _, _| {
            u.file_drag_active.set(false);
            u.schedule_selection_update();
            false
        });
    }

    // A rectangle or range selection can emit hundreds of signals in one
    // gesture. Keep selection immediate, but coalesce expensive consumers.
    fn schedule_selection_update(&self) {
        if self.rebuilding_inspector_source.get() {
            return;
        }
        if let Some(id) = self.selection_update.borrow_mut().take() {
            id.remove();
        }
        let u = self.clone();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(90), move || {
            u.selection_update.borrow_mut().take();
            if !u.window.is_visible() || u.file_drag_active.get() {
                return;
            }
            u.update_queue_actions();
            u.update_selection_count(u.state.borrow().shown.len());
            u.sync_inspector();
        });
        *self.selection_update.borrow_mut() = Some(id);
    }
    fn selected_files(&self) -> Vec<PathBuf> {
        let state = self.state.borrow();
        self.selected_grid_positions()
            .into_iter()
            .filter_map(|i| state.shown.get(i))
            .filter_map(|&i| state.entries.get(i))
            .map(|e| e.path.clone())
            .collect()
    }
    fn selected(&self) -> Vec<PathBuf> {
        let state = self.state.borrow();
        self.selected_grid_positions()
            .into_iter()
            .filter_map(|i| state.shown.get(i))
            .filter_map(|&i| state.entries.get(i))
            .filter(|e| e.error.is_none())
            .map(|e| e.path.clone())
            .collect()
    }
    fn busy(&self, value: bool) {
        self.state.borrow_mut().busy = value;
        self.add.set_sensitive(!value);
        self.send.set_sensitive(
            !value && self.state.borrow().pending_jobs > 0 && !self.state.borrow().blocked,
        );
        self.update_queue_actions();
    }
    fn reload_queue(&self) {
        if self.state.borrow().batch_stop.is_some() {
            return;
        }
        let ui = self.clone();
        work(
            || result(queue::views()),
            move |out| match out {
                Ok(jobs) => ui.render_queue(jobs),
                Err(e) => ui.report(&e),
            },
        );
    }
    fn render_queue(&self, jobs: Vec<JobView>) {
        self.rebuilding_inspector_source.set(true);
        let selected = self.selected_jobs();
        while let Some(child) = self.tray.first_child() {
            self.tray.remove(&child);
        }
        {
            let mut state = self.state.borrow_mut();
            state.jobs = jobs.iter().map(|j| j.id).collect();
            state.job_details = jobs
                .iter()
                .map(|j| {
                    (
                        j.id,
                        hoop_preview::SelectionItem::queued(j, &state.preferences.planning),
                    )
                })
                .collect();
            state.job_indicators.clear();
            state.pending_jobs = jobs.iter().filter(|j| j.state == "pending").count();
            state.pending_ids = jobs
                .iter()
                .filter(|j| j.state == "pending")
                .map(|j| j.id)
                .collect();
            state.blocked = jobs
                .iter()
                .any(|j| matches!(j.state.as_str(), "sending" | "uncertain" | "acknowledged"));
        }
        self.queue_title
            .set_text(&format!("Fila de transferências · {}", jobs.len()));
        self.queue_stack
            .set_visible_child_name(if jobs.is_empty() { "empty" } else { "jobs" });
        self.send.set_sensitive(
            !self.state.borrow().busy
                && self.state.borrow().pending_jobs > 0
                && !self.state.borrow().blocked,
        );
        for (index, job) in jobs.into_iter().enumerate() {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 5);
            card.add_css_class("queue-card");
            card.set_width_request(120);
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let id = label(&format!("{:02}", index + 1), "dim-label");
            id.set_hexpand(true);
            top.append(&id);
            if job.state == "failed" {
                let retry = icon("view-refresh-symbolic", "Retornar à fila");
                let ui = self.clone();
                let id = job.id;
                retry.connect_clicked(move |_| {
                    ui.queue_action(move || {
                        result(Queue::open().and_then(|q| q.resolve(id, "not-received")))
                    })
                });
                retry.add_css_class("flat");
                retry.add_css_class("queue-action");
                top.append(&retry);
            }
            if matches!(
                job.state.as_str(),
                "pending" | "failed" | "confirmed" | "operator-confirmed"
            ) {
                let remove = icon("window-close-symbolic", "Remover da fila");
                let ui = self.clone();
                let id = job.id;
                remove.connect_clicked(move |_| {
                    ui.queue_action(move || result(Queue::open().and_then(|mut q| q.remove(id))))
                });
                remove.add_css_class("flat");
                remove.add_css_class("queue-action");
                top.append(&remove);
            } else if matches!(job.state.as_str(), "uncertain" | "acknowledged") {
                let review = icon("dialog-warning-symbolic", "Verificar recebimento");
                let ui = self.clone();
                let id = job.id;
                review.connect_clicked(move |_| ui.review(id));
                review.add_css_class("flat");
                review.add_css_class("queue-action");
                top.append(&review);
            }
            card.append(&top);
            card.append(&picture(job.preview.as_deref(), 76));
            let title = label(&job.name, "");
            title.set_max_width_chars(16);
            title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            card.append(&title);
            let status = job_status(&job.state);
            let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            let (symbol, class) = match job.state.as_str() {
                "confirmed" | "operator-confirmed" => ("emblem-ok-symbolic", "success"),
                "failed" => ("dialog-error-symbolic", "error"),
                "uncertain" | "acknowledged" => ("dialog-warning-symbolic", "warning"),
                "sending" => ("network-transmit-receive-symbolic", "dim-label"),
                _ => ("document-send-symbolic", "dim-label"),
            };
            let image = gtk::Image::from_icon_name(symbol);
            image.add_css_class(class);
            status_row.append(&image);
            let status_label = label(status, class);
            status_row.append(&status_label);
            self.state
                .borrow_mut()
                .job_indicators
                .insert(job.id, (image, status_label));
            card.append(&status_row);
            if let (Some(p), Some((_, _, stitches, blocks))) = (job.timing, job.metadata) {
                let time = label(
                    &format!(
                        "~{} de bordado",
                        crate::timing::duration(p.estimate(stitches, blocks))
                    ),
                    "caption",
                );
                time.set_tooltip_text(Some("Estimativa de costura, não de transferência"));
                card.append(&time);
            }
            card.set_tooltip_text(Some(&format!("Destino: {}\n{}", job.host, job.detail)));
            card.set_widget_name(&format!("job-{}", job.id));
            if job.state == "pending" {
                queue_drag::attach(self, &card, job.id);
            }
            self.tray.insert(&card, -1);
            if selected.contains(&job.id)
                && let Some(child) = self.tray.child_at_index(index as i32)
            {
                self.tray.select_child(&child);
            }
        }
        self.rebuilding_inspector_source.set(false);
        self.update_queue_actions();
        self.sync_inspector();
    }
    fn update_queue_actions(&self) {
        let enabled = !self.state.borrow().busy && !self.selected_jobs().is_empty();
        for button in &self.queue_buttons {
            button.set_sensitive(enabled);
        }
        let state = self.state.borrow();
        let selected = self.tray.selected_children();
        let pending = enabled
            && selected.iter().all(|c| {
                state
                    .jobs
                    .get(c.index() as usize)
                    .is_some_and(|id| state.pending_ids.contains(id))
            });
        self.queue_buttons[0].set_sensitive(pending);
        self.queue_buttons[1].set_sensitive(pending);
        self.send_selected.set_sensitive(pending && !state.blocked);
        self.change_destination.set_sensitive(pending);
    }
    fn clear_drag_feedback(&self) {
        self.queue_area.remove_css_class("drop-active");
        self.queue_title.set_text(&format!(
            "Fila de transferências · {}",
            self.state.borrow().jobs.len()
        ));
    }
    fn drag_feedback(&self, target: &gtk::DropTarget) -> gdk::DragAction {
        if self.state.borrow().busy || self.machines.selected().is_none() {
            self.clear_drag_feedback();
            return gdk::DragAction::empty();
        }
        let hint = match target.value() {
            Some(value) => match drop_paths(&value) {
                Some(paths) => format!("Solte para adicionar {} matriz(es)", paths.len()),
                None => {
                    self.clear_drag_feedback();
                    return gdk::DragAction::empty();
                }
            },
            None => "Solte para adicionar à fila".into(),
        };
        self.queue_area.add_css_class("drop-active");
        self.queue_title.set_text(&hint);
        gdk::DragAction::COPY
    }
    fn selected_jobs(&self) -> Vec<i64> {
        let state = self.state.borrow();
        self.tray
            .selected_children()
            .iter()
            .filter_map(|c| state.jobs.get(c.index() as usize).copied())
            .collect()
    }
    fn remove_selected(&self) {
        let ids = self.selected_jobs();
        if ids.is_empty() {
            return;
        }
        self.queue_action(move || result(Queue::open().and_then(|mut q| q.remove_many(&ids))));
    }
    fn change_destination(&self) {
        let ids = self.selected_jobs();
        if self.state.borrow().busy || ids.is_empty() {
            return;
        }
        let u = self.clone();
        work(
            || result(crate::devices::list()),
            move |out| {
                let devices = match out {
                    Ok(d) if !d.is_empty() => d,
                    Ok(_) => {
                        u.report("Cadastre uma máquina de destino primeiro.");
                        return;
                    }
                    Err(e) => {
                        u.report(&e);
                        return;
                    }
                };
                let dialog = adw::AlertDialog::new(
                    Some("Alterar destino"),
                    Some(&format!(
                        "Escolha o destino para {} matriz(es) pendente(s). Nenhuma transferência será iniciada.",
                        ids.len()
                    )),
                );
                let names = devices
                    .iter()
                    .map(|d| format!("{} · {}", d.name, d.host))
                    .collect::<Vec<_>>();
                let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
                let picker = gtk::DropDown::from_strings(&refs);
                if let Some(selected) = u.machines.selected()
                    && let Some(index) = devices.iter().position(|d| d.id == selected.id)
                {
                    picker.set_selected(index as u32);
                }
                dialog.set_extra_child(Some(&picker));
                dialog.add_response("cancel", "Cancelar");
                dialog.add_response("apply", "Alterar destino");
                dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
                dialog.set_close_response("cancel");
                let window = u.window.clone();
                dialog.connect_response(Some("apply"), move |_, _| {
                    let Some(device) = devices.get(picker.selected() as usize) else {
                        return;
                    };
                    let device_id = device.id.clone();
                    let ids = ids.clone();
                    u.queue_action(move || {
                        result((|| {
                            // Resolve the latest registered address for the chosen identity.
                            let device = crate::devices::list()?
                                .into_iter()
                                .find(|d| d.id == device_id)
                                .ok_or("Machine is no longer registered")?;
                            Queue::open()?.retarget(&ids, device.host, &device.id)
                        })())
                    });
                });
                dialog.present(Some(&window));
            },
        );
    }

    fn move_selected(&self, direction: i32) {
        let ids = self.selected_jobs();
        if ids.is_empty() {
            return;
        }
        self.queue_action(move || {
            result(Queue::open().and_then(|mut q| q.reorder(&ids, direction)))
        });
    }
    fn queue_action(&self, task: impl FnOnce() -> Outcome<()> + Send + 'static) {
        self.queue_action_with(task, |u, ()| u.report("Operação concluída"));
    }
    fn queue_action_with<T: Send + 'static>(
        &self,
        task: impl FnOnce() -> Outcome<T> + Send + 'static,
        done: impl FnOnce(&Self, T) + 'static,
    ) {
        if self.state.borrow().busy {
            return;
        }
        self.busy(true);
        self.report("Operação de transferência em andamento…");
        let ui = self.clone();
        work(task, move |out| {
            let u = ui.clone();
            work(
                || result(queue::views()),
                move |snapshot| {
                    match snapshot {
                        Ok(jobs) => u.render_queue(jobs),
                        Err(e) => u.report(&e),
                    }
                    u.busy(false);
                    match out {
                        Ok(value) => done(&u, value),
                        Err(e) => {
                            u.report(&e);
                            let dialog =
                                adw::AlertDialog::new(Some("Operação não concluída"), Some(&e));
                            dialog.add_response("close", "Fechar");
                            dialog.present(Some(&u.window));
                        }
                    }
                },
            );
        });
    }
    fn review(&self, id: i64) {
        let dialog = adw::AlertDialog::new(
            Some("Verificar recebimento"),
            Some(
                "Confira o arquivo diretamente na máquina. Não autorize um reenvio se a matriz já estiver presente.",
            ),
        );
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("received", "Recebido");
        dialog.add_response("not-received", "Não recebido");
        dialog.set_response_appearance("not-received", adw::ResponseAppearance::Destructive);
        let ui = self.clone();
        dialog.connect_response(None, move |_, r| {
            if r != "cancel" {
                let r = r.to_string();
                ui.queue_action(move || result(Queue::open().and_then(|q| q.resolve(id, &r))));
            }
        });
        dialog.present(Some(&self.window));
    }
    fn enqueue(&self) {
        self.enqueue_paths(self.selected());
    }
    fn enqueue_paths(&self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            self.report("Selecione pelo menos uma matriz válida.");
            return;
        }
        if paths.iter().any(|p| {
            !p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("pes"))
        }) {
            self.report(
                "A transferência Brother aceita apenas PES. Outros formatos compatíveis estão disponíveis para visualização.",
            );
            return;
        }
        let Some(device) = self.machines.selected() else {
            self.report("Cadastre e selecione uma máquina de destino.");
            return;
        };
        self.queue_action_with(
            move || {
                result(Queue::open().and_then(|mut q| q.add_batch(device.host, &device.id, &paths)))
            },
            |ui, rotations| {
                ui.report("Matrizes adicionadas à fila");
                if !rotations.is_empty() {
                    let dialog = rotation_warning::dialog(&rotations, "Rotação necessária");
                    dialog.add_response("close", "Entendi");
                    dialog.set_response_appearance("close", adw::ResponseAppearance::Suggested);
                    dialog.set_close_response("close");
                    dialog.set_default_response(Some("close"));
                    dialog.present(Some(&ui.window));
                }
            },
        );
    }
    fn send(&self) {
        self.confirm_batch(None);
    }
    fn send_selected(&self) {
        let ids = self.selected_jobs();
        if !ids.is_empty() {
            self.confirm_batch(Some(ids));
        }
    }
    fn confirm_batch(&self, selection: Option<Vec<i64>>) {
        if self.state.borrow().busy {
            return;
        }
        self.busy(true);
        self.report("Validando matrizes antes do envio…");
        let u = self.clone();
        work(
            move || result(Queue::open().and_then(|q| q.preflight(selection.as_deref()))),
            move |out| {
                u.busy(false);
                match out {
                    Ok(report) => {
                        u.report(&format!(
                            "{} matriz(es) passaram na validação local",
                            report.ids.len()
                        ));
                        u.confirm_validated_batch(report);
                    }
                    Err(e) => {
                        u.report("Validação de transferência falhou");
                        let dialog = adw::AlertDialog::new(
                            Some("Não foi possível preparar o envio"),
                            Some(&e),
                        );
                        dialog.add_response("close", "Fechar");
                        dialog.present(Some(&u.window));
                    }
                }
            },
        );
    }

    fn confirm_validated_batch(&self, report: queue::Preflight) {
        let title = format!("Enviar {} matriz(es)?", report.ids.len());
        let requires_rotation = !report.rotations.is_empty();
        let dialog = if requires_rotation {
            rotation_warning::dialog(&report.rotations, &title)
        } else {
            adw::AlertDialog::new(
                Some(&title),
                Some("A máquina e o espaço disponível serão verificados antes do envio."),
            )
        };
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response(
            "send",
            if requires_rotation {
                "Enviar mesmo assim"
            } else {
                "Enviar"
            },
        );
        dialog.set_close_response("cancel");
        if requires_rotation {
            dialog.set_default_response(Some("cancel"));
        }
        dialog.set_response_appearance(
            "send",
            if requires_rotation {
                adw::ResponseAppearance::Destructive
            } else {
                adw::ResponseAppearance::Suggested
            },
        );
        let ui = self.clone();
        dialog.connect_response(Some("send"), move |_, _| {
            ui.start_batch(report.ids.clone(), report.rotations.clone());
        });
        dialog.present(Some(&self.window));
    }
    fn start_batch(&self, selection: Vec<i64>, approved_rotations: Vec<queue::RotationWarning>) {
        if self.state.borrow().busy {
            return;
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.state.borrow_mut().batch_stop = Some(stop.clone());
        self.busy(true);
        self.stop_batch.set_visible(true);
        self.stop_batch.set_sensitive(true);
        self.batch_progress.set_visible(true);
        self.batch_progress.set_fraction(0.);
        self.batch_progress.set_text(Some("Preparando envio…"));
        let (tx, rx) = std::sync::mpsc::channel::<queue::Progress>();
        let ui = self.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            for p in rx.try_iter() {
                if let Some((id, _)) = &p.current {
                    ui.update_job_indicator(*id, false);
                }
                if let Some(id) = p.last_confirmed {
                    ui.update_job_indicator(id, true);
                }
                let fraction = if p.total == 0 {
                    0.
                } else {
                    p.completed as f64 / p.total as f64
                };
                ui.batch_progress.set_fraction(fraction);
                let text = if let Some((_, name)) = &p.current {
                    format!("{} / {} · {}", p.completed, p.total, name)
                } else {
                    format!("{} / {} recebidas", p.completed, p.total)
                };
                ui.batch_progress.set_text(Some(&text));
                ui.report(&text);
            }
            if ui.state.borrow().batch_stop.is_some() {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });
        let ui = self.clone();
        work(
            move || {
                result(Queue::open().and_then(|q| {
                    q.run_batch(Some(&selection), &approved_rotations, &stop, |p| {
                        let _ = tx.send(p);
                    })
                }))
            },
            move |r| {
                ui.state.borrow_mut().batch_stop = None;
                ui.stop_batch.set_visible(false);
                ui.batch_progress.set_visible(false);
                // Keep mutations disabled until the authoritative database snapshot arrives.
                let u = ui.clone();
                work(
                    || result(queue::views()),
                    move |out| {
                        match out {
                            Ok(jobs) => u.render_queue(jobs),
                            Err(e) => u.report(&e),
                        }
                        u.busy(false);
                        match r {
                            Ok(report) => {
                                let text = format!(
                                    "{}: {} de {} matrizes recebidas",
                                    if report.stopped {
                                        "Envio pausado"
                                    } else {
                                        "Envio concluído"
                                    },
                                    report.completed,
                                    report.total
                                );
                                u.report(&text);
                                if !report.stopped
                                    && report.total > 0
                                    && report.completed == report.total
                                {
                                    let message = if report.total == 1 {
                                        "Matriz recebida com sucesso".to_string()
                                    } else {
                                        format!("{} matrizes recebidas com sucesso", report.total)
                                    };
                                    u.transfer_toast(&message, "emblem-ok-symbolic", "success", 5);
                                }
                            }
                            Err(e) => {
                                u.report(&e);
                                if u.state.borrow().blocked {
                                    u.transfer_toast(
                                        "Recebimento não confirmado. Confira a máquina.",
                                        "dialog-warning-symbolic",
                                        "warning",
                                        8,
                                    );
                                } else {
                                    u.transfer_toast(
                                        "Envio não concluído. Confira a fila.",
                                        "dialog-error-symbolic",
                                        "error",
                                        8,
                                    );
                                }
                            }
                        }
                    },
                );
            },
        );
    }
    fn update_job_indicator(&self, id: i64, confirmed: bool) {
        let state = self.state.borrow();
        let Some((image, label)) = state.job_indicators.get(&id) else {
            return;
        };
        image.set_icon_name(Some(if confirmed {
            "emblem-ok-symbolic"
        } else {
            "network-transmit-receive-symbolic"
        }));
        label.set_text(if confirmed { "Recebido" } else { "Enviando" });
        if confirmed {
            image.remove_css_class("dim-label");
            label.remove_css_class("dim-label");
            image.add_css_class("success");
            label.add_css_class("success");
        }
    }
    fn stop_batch(&self) {
        if let Some(stop) = &self.state.borrow().batch_stop {
            stop.store(true, std::sync::atomic::Ordering::Release);
            self.stop_batch.set_sensitive(false);
            self.report("Pausa solicitada. Aguardando confirmação do envio atual…");
        }
    }
    fn register_library(&self, path: PathBuf) {
        let dialog = adw::AlertDialog::new(
            Some("Adicionar biblioteca"),
            Some("Escolha um nome para esta pasta. Os arquivos não serão movidos."),
        );
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let location = label(&path.to_string_lossy(), "dim-label");
        location.set_wrap(true);
        content.append(&location);
        let entry = gtk::Entry::builder()
            .placeholder_text("Nome da biblioteca")
            .text(name(&path))
            .activates_default(true)
            .build();
        content.append(&entry);
        dialog.set_extra_child(Some(&content));
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("add", "Adicionar");
        dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("add"));
        {
            let d = dialog.clone();
            entry.connect_changed(move |e| {
                d.set_response_enabled("add", !e.text().trim().is_empty())
            });
        }
        let u = self.clone();
        dialog.connect_response(Some("add"), move |_, _| {
            let u = u.clone();
            let path = path.clone();
            let title = entry.text().trim().to_owned();
            u.report("Adicionando biblioteca…");
            work(
                move || result(Library::open().and_then(|mut db| db.register(&path, &title))),
                move |r| match r {
                    Ok(path) => {
                        u.index_libraries(vec![path.clone()]);
                        u.navigate(Source::Fixed(Some(path)));
                    }
                    Err(e) => u.report(&e),
                },
            );
        });
        dialog.present(Some(&self.window));
    }
    fn pin(&self) {
        let Source::Files(path) = self.state.borrow().source.clone() else {
            return;
        };
        self.register_library(path);
    }
    fn choose(&self) {
        let fixed = self.fixed.is_active();
        let d = gtk::FileDialog::builder()
            .title(if fixed {
                "Adicionar pasta à biblioteca"
            } else {
                "Escolher pasta"
            })
            .build();
        let u = self.clone();
        d.select_folder(Some(&self.window), gio::Cancellable::NONE, move |out| {
            if let Ok(file) = out
                && let Some(path) = file.path()
            {
                if fixed {
                    u.register_library(path);
                } else {
                    u.navigate(Source::Files(path));
                }
            }
        });
    }
}

fn drop_paths(value: &glib::Value) -> Option<Vec<PathBuf>> {
    let files = value.get::<gdk::FileList>().ok()?;
    let paths = files
        .files()
        .iter()
        .map(gio::File::path)
        .collect::<Option<Vec<_>>>()?;
    (!paths.is_empty()
        && paths.iter().all(|p| {
            p.is_absolute()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("pes"))
        }))
    .then_some(paths)
}

fn build(app: &adw::Application) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("StitchHub")
        .default_width(1180)
        .default_height(800)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let header = adw::HeaderBar::new();
    let add = gtk::Button::with_label("Adicionar à fila");
    add.add_css_class("suggested-action");
    header.pack_end(&add);
    let inspector_toggle = gtk::ToggleButton::builder()
        .icon_name("sidebar-show-right-symbolic")
        .tooltip_text("Mostrar ou ocultar visualizador")
        .active(true)
        .build();
    header.pack_end(&inspector_toggle);
    root.append(&header);
    let main = gtk::Paned::new(gtk::Orientation::Horizontal);
    main.set_position(250);
    main.set_vexpand(true);
    main.set_shrink_start_child(false);
    main.set_resize_start_child(false);
    main.set_resize_end_child(true);
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 10);
    sidebar.add_css_class("sidebar");
    sidebar.set_size_request(210, -1);
    let modes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    modes.add_css_class("linked");
    let files = gtk::ToggleButton::with_label("Arquivos");
    files.set_hexpand(true);
    files.set_active(true);
    let fixed = gtk::ToggleButton::with_label("Bibliotecas");
    fixed.set_hexpand(true);
    fixed.set_group(Some(&files));
    modes.append(&files);
    modes.append(&fixed);
    sidebar.append(&modes);
    let nav = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let parent = icon("go-up-symbolic", "Pasta superior");
    let choose = icon("folder-open-symbolic", "Escolher pasta");
    let pin = icon("list-add-symbolic", "Fixar como biblioteca");
    nav.append(&parent);
    nav.append(&choose);
    nav.append(&pin);
    sidebar.append(&nav);
    let folders = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let tree_scroll = scroll(&folders);
    tree_scroll.set_hscrollbar_policy(gtk::PolicyType::Automatic);
    sidebar.append(&tree_scroll);
    sidebar.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    sidebar.append(&label("Máquina de destino", "heading"));
    let machines = MachinePanel::new(&window);
    sidebar.append(&machines.widget);
    let settings = gtk::Button::new();
    settings.add_css_class("flat");
    let settings_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    settings_row.append(&gtk::Image::from_icon_name("preferences-system-symbolic"));
    settings_row.append(&label("Configurações", ""));
    settings.set_child(Some(&settings_row));
    sidebar.append(&settings);
    main.set_start_child(Some(&sidebar));
    let right = gtk::Paned::new(gtk::Orientation::Vertical);
    right.set_position(485);
    right.set_shrink_end_child(false);
    right.set_resize_start_child(true);
    right.set_resize_end_child(false);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 10);
    content.add_css_class("workspace");
    let heading = label("Biblioteca", "title-2");
    heading.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    let heading_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let nav_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    nav_buttons.add_css_class("linked");
    let back = icon("go-previous-symbolic", "Voltar (Alt+←)");
    let forward = icon("go-next-symbolic", "Avançar (Alt+→)");
    nav_buttons.append(&back);
    nav_buttons.append(&forward);
    heading_row.append(&nav_buttons);
    heading_row.append(&heading);
    content.append(&heading_row);
    let pathbar = gtk::Entry::builder()
        .placeholder_text("Caminho da pasta")
        .hexpand(true)
        .build();
    let breadcrumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let crumb_scroll = gtk::ScrolledWindow::builder()
        .child(&breadcrumbs)
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .build();
    let crumb_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    crumb_row.append(&crumb_scroll);
    let edit_path = icon("document-edit-symbolic", "Editar caminho (Ctrl+L)");
    edit_path.add_css_class("flat");
    crumb_row.append(&edit_path);
    let path_stack = gtk::Stack::new();
    path_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    path_stack.set_transition_duration(120);
    path_stack.add_named(&crumb_row, Some("crumbs"));
    path_stack.add_named(&pathbar, Some("entry"));
    content.append(&path_stack);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Pesquisar matrizes (Ctrl+F)")
        .hexpand(true)
        .build();
    search.update_property(&[gtk::accessible::Property::Label("Pesquisar matrizes")]);
    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    toolbar.append(&search);
    let refresh = icon("view-refresh-symbolic", "Atualizar (F5)");
    refresh.add_css_class("flat");
    toolbar.append(&refresh);
    let view = gtk::MenuButton::builder()
        .icon_name("view-grid-symbolic")
        .tooltip_text("Visualização e ordenação")
        .build();
    view.add_css_class("flat");
    let options = gtk::Popover::new();
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 6);
    menu.set_margin_top(8);
    menu.set_margin_bottom(8);
    menu.set_margin_start(8);
    menu.set_margin_end(8);
    menu.append(&label("Visualização", "heading"));
    let views = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    views.add_css_class("linked");
    let grid_button = gtk::ToggleButton::builder()
        .label("Grade")
        .active(true)
        .build();
    let list_button = gtk::ToggleButton::with_label("Lista");
    list_button.set_group(Some(&grid_button));
    views.append(&grid_button);
    views.append(&list_button);
    menu.append(&views);
    menu.append(&label("Ordenar por", "heading"));
    let sort = gtk::DropDown::from_strings(&["Nome", "Pontos", "Cores", "Dimensões"]);
    menu.append(&sort);
    let zoomrow = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let zoom_out = icon("zoom-out-symbolic", "Diminuir miniaturas");
    let zoom_in = icon("zoom-in-symbolic", "Aumentar miniaturas");
    zoomrow.append(&zoom_out);
    let zoomlabel = label("Miniaturas", "");
    zoomlabel.set_hexpand(true);
    zoomrow.append(&zoomlabel);
    zoomrow.append(&zoom_in);
    menu.append(&zoomrow);
    let select_all = gtk::Button::with_label("Selecionar tudo");
    select_all.add_css_class("flat");
    menu.append(&select_all);
    let export_catalog = gtk::Button::with_label("Estúdio do catálogo…");
    export_catalog.add_css_class("flat");
    menu.append(&export_catalog);
    let hoops = gtk::Button::with_label("Ver compatibilidade de bastidores");
    hoops.add_css_class("flat");
    menu.append(&hoops);
    options.set_child(Some(&menu));
    view.set_popover(Some(&options));
    toolbar.append(&view);
    content.append(&toolbar);
    let count = label("0 matrizes", "dim-label");
    let grid_model = gio::ListStore::new::<glib::BoxedAnyObject>();
    let grid_selection = gtk::MultiSelection::new(Some(grid_model.clone()));
    let grid_factory = gtk::SignalListItemFactory::new();
    let grid = gtk::GridView::builder()
        .model(&grid_selection)
        .factory(&grid_factory)
        .min_columns(1)
        .max_columns(8)
        .enable_rubberband(true)
        .single_click_activate(false)
        .build();
    let grid_scroll = scroll(&grid);
    let design_area = gtk::Overlay::new();
    design_area.set_child(Some(&grid_scroll));
    content.append(&design_area);
    let inspector = hoop_preview::Inspector::new();
    let workspace = gtk::Paned::new(gtk::Orientation::Horizontal);
    workspace.set_start_child(Some(&content));
    workspace.set_end_child(Some(&inspector.widget));
    workspace.set_resize_start_child(true);
    workspace.set_resize_end_child(false);
    workspace.set_shrink_end_child(false);
    // Keep the layout stable as selection changes. Restore the last width
    // when the inspector is manually reopened.
    workspace.add_tick_callback(|split, _| {
        if split.width() > 400 {
            split.set_position(split.width() - 305);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
    {
        let weak = workspace.downgrade();
        let width = Rc::new(std::cell::Cell::new(305));
        let fade = RefCell::new(None::<adw::TimedAnimation>);
        inspector.widget.connect_visible_notify(move |widget| {
            if let Some(animation) = fade.borrow_mut().take() {
                animation.skip();
            }
            if let Some(split) = weak.upgrade() {
                if widget.is_visible() {
                    *fade.borrow_mut() = Some(fade_in(widget));
                    let width = width.get();
                    split.add_tick_callback(move |split, _| {
                        if split.width() > 400 {
                            split.set_position((split.width() - width).max(0));
                            glib::ControlFlow::Break
                        } else {
                            glib::ControlFlow::Continue
                        }
                    });
                } else if widget.width() > 0 {
                    width.set(widget.width());
                }
            }
        });
    }
    right.set_start_child(Some(&workspace));
    let queue = gtk::Box::new(gtk::Orientation::Vertical, 8);
    queue.add_css_class("queue-panel");
    queue.set_height_request(190);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let title = label("Fila de transferências", "title-4");
    title.set_hexpand(true);
    controls.append(&title);
    let up = icon("go-previous-symbolic", "Mover seleção para o início");
    let down = icon("go-next-symbolic", "Mover seleção para o fim");
    let remove_selected = icon("edit-delete-symbolic", "Remover seleção da fila");
    controls.append(&up);
    controls.append(&down);
    controls.append(&remove_selected);
    let reload = icon("view-refresh-symbolic", "Atualizar fila");
    controls.append(&reload);
    let send = gtk::Button::with_label("Enviar fila");
    send.add_css_class("suggested-action");
    controls.append(&send);
    let more = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text("Ações da fila")
        .build();
    let menu = gtk::Popover::new();
    let actions = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let send_selected = gtk::Button::with_label("Enviar selecionadas");
    send_selected.add_css_class("flat");
    let history = icon(
        "document-open-recent-symbolic",
        "Histórico de transferências",
    );
    controls.append(&history);
    let change_destination = gtk::Button::with_label("Alterar destino das selecionadas");
    change_destination.add_css_class("flat");
    actions.append(&send_selected);
    actions.append(&change_destination);
    menu.set_child(Some(&actions));
    more.set_popover(Some(&menu));
    controls.append(&more);
    let stop_batch = gtk::Button::with_label("Pausar após matriz atual");
    stop_batch.set_visible(false);
    controls.append(&stop_batch);
    queue.append(&controls);
    let batch_progress = gtk::ProgressBar::new();
    batch_progress.set_show_text(true);
    batch_progress.set_visible(false);
    queue.append(&batch_progress);
    let tray = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::Multiple)
        .min_children_per_line(1)
        .max_children_per_line(12)
        .column_spacing(6)
        .homogeneous(true)
        .activate_on_single_click(false)
        .build();
    tray.set_valign(gtk::Align::Start);
    let queue_stack = gtk::Stack::new();
    queue_stack.set_vexpand(true);
    let empty = gtk::Box::new(gtk::Orientation::Vertical, 6);
    empty.set_halign(gtk::Align::Center);
    empty.set_valign(gtk::Align::Center);
    let empty_icon = gtk::Image::from_icon_name("document-send-symbolic");
    empty_icon.set_pixel_size(32);
    empty_icon.add_css_class("dim-label");
    empty.append(&empty_icon);
    let empty_title = label("Nenhuma matriz na fila", "heading");
    empty_title.set_xalign(0.5);
    empty.append(&empty_title);
    let empty_hint = label(
        "Arraste arquivos PES para cá ou use Adicionar à fila.",
        "dim-label",
    );
    empty_hint.set_xalign(0.5);
    empty.append(&empty_hint);
    let empty_area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    empty_area.set_vexpand(true);
    empty_area.set_hexpand(true);
    empty_area.set_can_target(false);
    empty_area.set_focusable(false);
    empty_area.set_valign(gtk::Align::Fill);
    empty.set_vexpand(true);
    empty_area.append(&empty);
    queue_stack.add_named(&empty_area, Some("empty"));
    let queue_scroll = gtk::ScrolledWindow::builder()
        .child(&tray)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .build();
    queue_stack.add_named(&rubberband::wrap(&tray, &queue_scroll), Some("jobs"));
    queue_stack.set_visible_child_name("empty");
    let queue_area = gtk::Box::new(gtk::Orientation::Vertical, 0);
    queue_area.add_css_class("queue-drop");
    queue_area.append(&queue_stack);
    queue.append(&queue_area);
    let collapse = icon("pan-down-symbolic", "Recolher ou expandir fila");
    controls.prepend(&collapse);
    {
        let panel = queue.clone();
        let split = right.clone();
        let tray = queue_area.clone();
        let fade = RefCell::new(None::<adw::TimedAnimation>);
        collapse.connect_clicked(move |button| {
            if let Some(animation) = fade.borrow_mut().take() {
                animation.skip();
            }
            if tray.is_visible() {
                tray.set_visible(false);
                panel.set_height_request(-1);
                split.set_position(split.height() - 60);
                button.set_icon_name("pan-up-symbolic");
            } else {
                tray.set_visible(true);
                panel.set_height_request(190);
                split.set_position((split.height() - 218).max(150));
                button.set_icon_name("pan-down-symbolic");
                *fade.borrow_mut() = Some(fade_in(&tray));
            }
        });
    }
    right.set_end_child(Some(&queue));
    right.add_tick_callback(|split, _| {
        if split.height() > 350 {
            split.set_position(split.height() - 218);
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
    main.set_end_child(Some(&right));
    root.append(&main);
    let status = label("Pronto", "dim-label");
    status.add_css_class("statusbar");
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    status.set_hexpand(true);
    footer.append(&status);
    count.set_margin_end(12);
    footer.append(&count);
    root.append(&footer);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&root));
    let studio = gtk::Box::new(gtk::Orientation::Vertical, 0);
    studio.add_css_class("studio");
    studio.set_hexpand(true);
    studio.set_vexpand(true);
    studio.set_visible(false);
    let host = gtk::Overlay::new();
    host.set_child(Some(&toasts));
    host.add_overlay(&studio);
    window.set_content(Some(&host));
    let start =
        glib::user_special_dir(glib::UserDirectory::Documents).unwrap_or_else(glib::home_dir);
    let ui = Ui {
        window: window.clone(),
        state: Rc::new(RefCell::new(State {
            source: Source::Files(start.clone()),
            navigation: navigation::History::default(),
            tree_expansions: file_tree::Expansions::default(),
            clipboard: None,
            favorites: Vec::new(),
            entries: vec![],
            shown: vec![],
            generation: 0,
            busy: false,
            file_operation: false,
            list: false,
            thumbnail: 124,
            sort: 0,
            jobs: vec![],
            job_details: HashMap::new(),
            pending_jobs: 0,
            pending_ids: HashSet::new(),
            job_indicators: HashMap::new(),
            blocked: false,
            batch_stop: None,
            last_folder: start.clone(),
            preferences: Preferences::load().unwrap_or_default(),
            pending_file: None,
            indexing: HashSet::new(),
            live_folder: false,
        })),
        folders,
        favorite_panel: gtk::Box::new(gtk::Orientation::Vertical, 2),
        favorite_request: Default::default(),
        grid,
        grid_model,
        grid_selection,
        thumbnails: Rc::new(RefCell::new(thumbnails::Thumbnails::default())),
        search,
        heading,
        status,
        toasts,
        studio,
        machines,
        inspector,
        inspector_toggle: inspector_toggle.clone(),
        inspector_queue: Rc::new(std::cell::Cell::new(false)),
        rebuilding_inspector_source: Rc::new(std::cell::Cell::new(false)),
        selection_update: Rc::new(RefCell::new(None)),
        file_drag_active: Rc::new(std::cell::Cell::new(false)),
        pathbar,
        breadcrumbs,
        path_stack,
        tray,
        queue_stack,
        queue_area: queue_area.clone(),
        queue_buttons: [up.clone(), down.clone(), remove_selected.clone()],
        queue_title: title,
        count,
        add,
        send,
        send_selected: send_selected.clone(),
        change_destination: change_destination.clone(),
        batch_progress,
        stop_batch: stop_batch.clone(),
        files,
        fixed,
        parent,
        back: back.clone(),
        forward: forward.clone(),
        switching_mode: Rc::new(std::cell::Cell::new(false)),
        pin,
        refresh,
        choose,
    };
    {
        let u = ui.clone();
        grid_factory.connect_bind(move |_, object| {
            let Some(item) = object.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(index) = item.item().and_downcast::<glib::BoxedAnyObject>() else {
                return;
            };
            let state = u.state.borrow();
            if let Some(entry) = state.entries.get(*index.borrow::<usize>()) {
                item.set_child(Some(&u.design_card(entry, state.list, state.thumbnail)));
            }
        });
        grid_factory.connect_unbind(|_, object| {
            if let Some(item) = object.downcast_ref::<gtk::ListItem>() {
                item.set_child(None::<&gtk::Widget>);
            }
        });
    }
    macro_rules! on {
        ($widget:expr,$method:ident) => {{
            let u = ui.clone();
            $widget.connect_clicked(move |_| u.$method());
        }};
    }
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    drop.set_preload(true);
    {
        let u = ui.clone();
        drop.connect_enter(move |target, _, _| u.drag_feedback(target));
    }
    {
        let u = ui.clone();
        drop.connect_motion(move |target, _, _| u.drag_feedback(target));
    }
    {
        let u = ui.clone();
        drop.connect_leave(move |_| u.clear_drag_feedback());
    }
    {
        let u = ui.clone();
        drop.connect_drop(move |_, value, _, _| {
            u.clear_drag_feedback();
            let Some(paths) = drop_paths(value) else {
                u.report("Arraste apenas arquivos PES locais.");
                return false;
            };
            if u.state.borrow().busy || u.machines.selected().is_none() {
                u.report("Selecione uma máquina disponível para preparar a fila.");
                return false;
            }
            u.enqueue_paths(paths);
            true
        });
    }
    ui.queue_area.add_controller(drop);
    {
        let u = ui.clone();
        ui.tray.connect_selected_children_changed(move |_| {
            if !u.rebuilding_inspector_source.get() {
                u.inspector_queue.set(true);
                u.schedule_selection_update();
            }
        });
    }
    ui.update_queue_actions();
    ui.send.set_sensitive(false);
    {
        let u = ui.clone();
        ui.grid.connect_activate(move |_, position| {
            let path = {
                let state = u.state.borrow();
                state
                    .shown
                    .get(position as usize)
                    .and_then(|&i| state.entries.get(i))
                    .filter(|e| e.error.is_none())
                    .map(|e| e.path.clone())
            };
            if let Some(path) = path {
                u.enqueue_paths(vec![path]);
            }
        });
    }
    {
        let u = ui.clone();
        sort.connect_selected_notify(move |s| {
            u.state.borrow_mut().sort = s.selected();
            u.render();
        });
    }
    {
        let u = ui.clone();
        zoom_out.connect_clicked(move |_| u.zoom(-22));
    }
    {
        let u = ui.clone();
        zoom_in.connect_clicked(move |_| u.zoom(22));
    }
    {
        let u = ui.clone();
        edit_path.connect_clicked(move |_| u.edit_path());
    }
    on!(settings, settings);
    on!(ui.add, enqueue);
    on!(remove_selected, remove_selected);
    {
        let u = ui.clone();
        up.connect_clicked(move |_| u.move_selected(-1));
    }
    {
        let u = ui.clone();
        down.connect_clicked(move |_| u.move_selected(1));
    }
    {
        let u = ui.clone();
        select_all.connect_clicked(move |_| {
            u.grid_selection.select_all();
        });
    }
    {
        let u = ui.clone();
        ui.pathbar.connect_activate(move |e| {
            let p = PathBuf::from(e.text().as_str());
            if p.is_absolute() && p.is_dir() {
                let source = u.state.borrow().source.clone();
                if let Some((root, _)) = source.collection() {
                    match p.canonicalize() {
                        Ok(path) if path.starts_with(root) => {
                            u.navigate(Source::within(root, path))
                        }
                        _ => u.report("O caminho deve estar dentro da biblioteca."),
                    }
                } else {
                    u.navigate(Source::Files(p));
                }
            } else {
                u.report("Informe um caminho absoluto de pasta válido.");
            }
        });
    }
    let scroll_controller = gtk::EventControllerScroll::new(
        gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
    );
    {
        let u = ui.clone();
        scroll_controller.connect_scroll(move |c, _, dy| {
            if c.current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK)
                && dy != 0.
            {
                u.zoom(if dy < 0. { 22 } else { -22 });
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }
    scroll_controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    ui.grid.add_controller(scroll_controller);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let u = ui.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            if u.studio.is_visible() {
                return glib::Propagation::Proceed;
            }
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let editing = gtk::prelude::GtkWindowExt::focus(&u.window)
                .is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::Entry>());
            let alt = mods.contains(gdk::ModifierType::ALT_MASK);
            if alt && !ctrl && !editing {
                match key {
                    gdk::Key::Left => u.history_step(true),
                    gdk::Key::Right => u.history_step(false),
                    _ => return glib::Propagation::Proceed,
                }
                return glib::Propagation::Stop;
            }
            let queue_focused = gtk::prelude::GtkWindowExt::focus(&u.window).is_some_and(|w| {
                w == u.tray.clone().upcast::<gtk::Widget>() || w.is_ancestor(&u.tray)
            });
            match (ctrl, key) {
                (true, gdk::Key::N | gdk::Key::n)
                    if mods.contains(gdk::ModifierType::SHIFT_MASK)
                        && !editing
                        && !queue_focused =>
                {
                    file_actions::new_folder(&u)
                }
                (true, gdk::Key::c | gdk::Key::x) if !editing && !queue_focused => {
                    file_actions::stage(
                        &u,
                        if key == gdk::Key::x {
                            crate::file_ops::Operation::Move
                        } else {
                            crate::file_ops::Operation::Copy
                        },
                        u.selected_files(),
                    );
                }
                (true, gdk::Key::v) if !editing && !queue_focused => {
                    file_actions::paste_current(&u)
                }
                (_, gdk::Key::F2) if !editing && !queue_focused => {
                    file_actions::rename_selected(&u)
                }

                (true, gdk::Key::l) => u.edit_path(),
                (true, gdk::Key::f) => {
                    u.search.grab_focus();
                }
                (true, gdk::Key::a) if !editing => {
                    let queue_focused =
                        gtk::prelude::GtkWindowExt::focus(&u.window).is_some_and(|w| {
                            w == u.tray.clone().upcast::<gtk::Widget>() || w.is_ancestor(&u.tray)
                        });
                    if queue_focused {
                        u.tray.select_all();
                    } else {
                        u.grid_selection.select_all();
                    }
                }
                (true, gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add) if !editing => {
                    u.zoom(22)
                }
                (true, gdk::Key::minus | gdk::Key::KP_Subtract) if !editing => u.zoom(-22),
                (true, gdk::Key::Return | gdk::Key::KP_Enter) if !editing => u.enqueue(),
                (_, gdk::Key::F5) => u.refresh.emit_clicked(),
                (_, gdk::Key::Escape)
                    if u.path_stack.visible_child_name().as_deref() == Some("entry") =>
                {
                    u.path_stack.set_visible_child_name("crumbs")
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
    }
    ui.window.add_controller(keys);
    {
        let u = ui.clone();
        let pop = options.clone();
        export_catalog.connect_clicked(move |_| {
            pop.popdown();
            u.export_catalog();
        });
    }
    {
        let u = ui.clone();
        let pop = options.clone();
        hoops.connect_clicked(move |_| {
            pop.popdown();
            u.inspect_hoops();
        });
    }
    {
        let u = ui.clone();
        inspector_toggle.connect_toggled(move |_| u.sync_inspector());
    }
    {
        let u = ui.clone();
        ui.grid_selection.connect_selection_changed(move |_, _, _| {
            if !u.rebuilding_inspector_source.get() {
                u.inspector_queue.set(false);
                u.schedule_selection_update();
            }
        });
    }
    rubberband::install(&ui.grid, &ui.grid_selection);
    for (widget, is_queue) in [
        (ui.grid.upcast_ref::<gtk::Widget>(), false),
        (ui.tray.upcast_ref::<gtk::Widget>(), true),
    ] {
        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let u = ui.clone();
        click.connect_pressed(move |_, _, _, _| {
            u.inspector_queue.set(is_queue);
            u.schedule_selection_update();
        });
        widget.add_controller(click);
    }
    {
        let u = ui.clone();
        ui.machines.on_profiles_changed(move || {
            let u = u.clone();
            glib::idle_add_local_once(move || {
                u.sync_inspector();
                if !u.state.borrow().busy {
                    u.reload_queue();
                }
            });
        });
    }
    on!(ui.send, send);
    on!(stop_batch, stop_batch);
    {
        let u = ui.clone();
        let m = menu.clone();
        change_destination.connect_clicked(move |_| {
            m.popdown();
            u.change_destination();
        });
    }
    {
        let u = ui.clone();
        let m = menu.clone();
        send_selected.connect_clicked(move |_| {
            m.popdown();
            u.send_selected();
        });
    }
    {
        let u = ui.clone();
        history.connect_clicked(move |_| history::show(&u));
    }
    {
        let u = ui.clone();
        ui.window.connect_close_request(move |_| {
            if u.state.borrow().file_operation {
                u.report("Aguarde a conclusão da organização dos arquivos.");
                return glib::Propagation::Stop;
            }
            if u.state.borrow().batch_stop.is_some() {
                u.report("Aguarde a confirmação da matriz atual antes de fechar.");
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }
    {
        let u = ui.clone();
        back.connect_clicked(move |_| u.history_step(true));
    }
    {
        let u = ui.clone();
        forward.connect_clicked(move |_| u.history_step(false));
    }
    file_actions::attach_background_menu(&ui, &design_area);
    on!(ui.choose, choose);
    on!(ui.pin, pin);
    on!(reload, reload_queue);
    {
        let u = ui.clone();
        ui.search.connect_search_changed(move |_| u.render());
    }
    {
        let u = ui.clone();
        ui.parent.connect_clicked(move |_| {
            let s = u.state.borrow().source.clone();
            match s {
                Source::Files(p) => {
                    if let Some(parent) = p.parent() {
                        u.navigate(Source::Files(parent.to_path_buf()));
                    }
                }
                Source::Fixed(Some(_)) => u.navigate(Source::Fixed(None)),
                Source::LibraryFolder(root, folder) => {
                    if let Some(parent) = folder.parent() {
                        u.navigate(Source::within(&root, parent.to_path_buf()));
                    }
                }
                _ => {}
            }
        });
    }
    {
        let u = ui.clone();
        ui.refresh.connect_clicked(move |_| {
            let s = u.state.borrow().source.clone();
            match s {
                Source::Fixed(Some(_)) | Source::LibraryFolder(_, _) => {
                    u.index_libraries(vec![s.collection().unwrap().0.to_path_buf()]);
                    u.navigate(s);
                }
                Source::Fixed(None) => {
                    let ui = u.clone();
                    work(
                        || result(Library::open().and_then(|db| db.roots())),
                        move |r| match r {
                            Ok(roots) => ui.index_libraries(roots),
                            Err(e) => ui.report(&e),
                        },
                    );
                }
                _ => u.navigate(s),
            }
        });
    }
    {
        let u = ui.clone();
        ui.files.connect_toggled(move |b| {
            if b.is_active() && !u.switching_mode.get() {
                let path = u.state.borrow().last_folder.clone();
                u.navigate(Source::Files(path));
            }
        });
    }
    {
        let u = ui.clone();
        ui.fixed.connect_toggled(move |b| {
            if b.is_active() && !u.switching_mode.get() {
                u.navigate(Source::Fixed(None));
            }
        });
    }
    {
        let u = ui.clone();
        list_button.connect_toggled(move |b| {
            u.state.borrow_mut().list = b.is_active();
            u.render();
        });
    }
    {
        let u = ui.clone();
        ui.inspector
            .connect_color_tester(move |window, source| u.open_color_test(window, source));
    }
    let start = ui.state.borrow().source.clone();
    ui.navigate(start);
    ui.reload_queue();
    {
        let u = ui.clone();
        work(
            || result(Library::open().and_then(|db| db.roots())),
            move |r| match r {
                Ok(roots) => u.index_libraries(roots),
                Err(e) => u.report(&e),
            },
        );
    }
    window.present();
    thumbnails::start(&ui, &grid_scroll);
    catalog_monitor::start(&ui);
    favorites::start(&ui);
}

pub fn run() -> std::process::ExitCode {
    let app = adw::Application::builder()
        .application_id("io.github.stitchhub.StitchHub")
        .build();
    app.connect_startup(|_|{
        gtk::Window::set_default_icon_name("io.github.stitchhub.StitchHub");
        let css=gtk::CssProvider::new();
        css.load_from_data(".inspector { border-left: 1px solid @borders; } .inspector-documents row:selected { background: alpha(@accent_bg_color,0.18); color: @view_fg_color; } .inspector-summary { background: @card_bg_color; padding: 10px; border-radius: 9px; } .hoop-cell { background: alpha(@view_fg_color,0.04); padding: 4px 5px; border-radius: 5px; } .inspector .success { color: @success_color; } .inspector .warning { color: @warning_color; } .inspector .error { color: @error_color; } .sidebar { padding: 12px; background: @sidebar_bg_color; } .studio { background: @window_bg_color; } .workspace { padding: 14px; } .queue-drop { border: 1px dashed @borders; border-radius: 10px; padding: 6px; transition: background-color 100ms ease-out; } .queue-drop.drop-active { border-color: @accent_color; background: alpha(@accent_bg_color,0.14); } .queue-card { padding: 6px; border-radius: 8px; background: @card_bg_color; } .queue-card.queue-insert-before { box-shadow: inset 3px 0 @accent_color; } .queue-card.queue-insert-after { box-shadow: inset -3px 0 @accent_color; } .queue-card.queue-dragging { opacity: 0.55; } .queue-action { padding: 2px; min-width: 24px; min-height: 24px; } .queue-card .success { color: @success_color; } .queue-card .warning { color: @warning_color; } .queue-card .error { color: @error_color; } .queue-panel { padding: 12px; background: @view_bg_color; border-top: 1px solid @borders; } .statusbar { padding: 6px 12px; border-top: 1px solid @borders; } .tree-expander { min-width: 22px; min-height: 26px; padding: 0; } .context-action { padding: 3px 7px; min-height: 24px; } .favorite-star { padding: 2px; min-width: 22px; min-height: 22px; } .tree-button { min-height: 26px; padding: 2px 5px; transition: background-color 100ms ease-out; } .folder-drop-active { box-shadow: inset 0 0 0 2px @accent_color; background: alpha(@accent_bg_color,0.24); } .tree-current { background: alpha(@accent_bg_color,0.23); } .breadcrumb { padding: 4px 7px; } .machine-card image.success { color: @success_color; } .machine-card image.error { color: @error_color; } .machine-card { padding: 10px; border-radius: 12px; background: @card_bg_color; } .design-placeholder { background: @card_bg_color; border-radius: 6px; padding: 6px; } .design-card { padding: 8px; border-radius: 9px; } flowboxchild { border-radius: 10px; } gridview > child { margin: 4px; border-radius: 10px; }");
        if let Some(display)=gdk::Display::default(){gtk::style_context_add_provider_for_display(&display,&css,gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);}
    });
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            build(app);
        }
    });
    if app.run() == glib::ExitCode::SUCCESS {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
