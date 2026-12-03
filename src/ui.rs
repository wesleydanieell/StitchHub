mod file_tree;
mod machine_panel;
mod preferences;
use crate::{
    library::{self, Entry, Library},
    queue::{self, JobView, Queue},
};
use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf, gio, glib};
use machine_panel::MachinePanel;
use preferences::Preferences;
use std::{
    cell::RefCell,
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
fn icon(name: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(name);
    b.set_tooltip_text(Some(tip));
    b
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
fn picture(svg: Option<&str>, size: i32) -> gtk::Picture {
    let picture = gtk::Picture::builder()
        .width_request(size)
        .height_request(size)
        .can_shrink(true)
        .content_fit(gtk::ContentFit::Contain)
        .build();
    if let Some(svg) = svg
        && let Ok(loader) = gdk_pixbuf::PixbufLoader::with_type("svg")
    {
        loader.set_size(size, size);
        if loader.write(svg.as_bytes()).is_ok()
            && loader.close().is_ok()
            && let Some(pixbuf) = loader.pixbuf()
        {
            picture.set_paintable(Some(&gdk::Texture::for_pixbuf(&pixbuf)));
        }
    }
    picture
}
#[derive(Clone)]
enum Source {
    Files(PathBuf),
    Fixed(Option<PathBuf>),
}
struct State {
    source: Source,
    entries: Vec<Entry>,
    shown: Vec<usize>,
    generation: u64,
    busy: bool,
    list: bool,
    thumbnail: i32,
    sort: u32,
    jobs: Vec<i64>,
    last_folder: PathBuf,
    preferences: Preferences,
    pending_file: Option<PathBuf>,
}
#[derive(Clone)]
struct Ui {
    window: adw::ApplicationWindow,
    state: Rc<RefCell<State>>,
    folders: gtk::Box,
    grid: gtk::FlowBox,
    search: gtk::SearchEntry,
    heading: gtk::Label,
    status: gtk::Label,
    machines: MachinePanel,
    pathbar: gtk::Entry,
    breadcrumbs: gtk::Box,
    path_stack: gtk::Stack,
    tray: gtk::FlowBox,
    queue_title: gtk::Label,
    count: gtk::Label,
    add: gtk::Button,
    send: gtk::Button,
    files: gtk::ToggleButton,
    fixed: gtk::ToggleButton,
    parent: gtk::Button,
    pin: gtk::Button,
    refresh: gtk::Button,
    choose: gtk::Button,
}
impl Ui {
    fn report(&self, text: &str) {
        self.status.set_text(text);
    }
    fn navigate(&self, source: Source) {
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
        self.render();
        clear(&self.folders);
        self.heading.set_text(match &task_source {
            Source::Files(_) => "Explorar arquivos",
            Source::Fixed(Some(p)) => p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Biblioteca"),
            Source::Fixed(None) => "Todas as bibliotecas",
        });
        let is_files = matches!(task_source, Source::Files(_));
        self.path_stack.set_visible(is_files);
        if let Source::Files(p) = &task_source {
            self.pathbar.set_text(&p.to_string_lossy());
            self.update_breadcrumbs(p);
            self.path_stack.set_visible_child_name("crumbs");
        }
        self.parent.set_sensitive(is_files);
        self.pin.set_sensitive(is_files);
        self.report("Carregando matrizes…");
        let ui = self.clone();
        work(
            move || match task_source {
                Source::Files(p) => result(library::browse(&p)),
                Source::Fixed(root) => result((|| {
                    let db = Library::open()?;
                    Ok((db.roots()?, db.entries(root.as_deref())?))
                })()),
            },
            move |out| {
                if ui.state.borrow().generation != generation {
                    return;
                }
                match out {
                    Ok((dirs, entries)) => {
                        if !is_files {
                            ui.folder_button("Todas as bibliotecas", Source::Fixed(None));
                        }
                        if is_files {
                            let Source::Files(current) = ui.state.borrow().source.clone() else {
                                return;
                            };
                            ui.file_tree(&current, dirs);
                        } else {
                            for path in dirs {
                                ui.library_row(path);
                            }
                        }
                        ui.state.borrow_mut().entries = entries;
                        ui.render();
                        let pending = ui.state.borrow_mut().pending_file.take();
                        if let Some(path) = pending {
                            ui.highlight_file(&path);
                        }
                        ui.report("Pronto");
                    }
                    Err(e) => ui.report(&e),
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
            PathBuf::from("/")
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
            } else if p == Path::new("/") {
                "/"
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
        if !path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("pes") || s.eq_ignore_ascii_case("pec"))
        {
            self.report("A grade exibe matrizes PES e PEC.");
            return;
        }
        let Some(parent) = path.parent() else {
            return;
        };
        let same = matches!(&self.state.borrow().source,Source::Files(p) if p==parent);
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
        if let Some(i) = index
            && let Some(child) = self.grid.child_at_index(i as i32)
        {
            self.grid.select_child(&child);
            child.grab_focus();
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
            .subtitle("Por padrão, apenas pastas aparecem na barra lateral.")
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
                    if matches!(source, Source::Files(_)) {
                        u.navigate(source);
                    }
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
                    if matches!(source, Source::Files(_)) {
                        u.navigate(source);
                    }
                }
                Err(e) => u.report(&e.to_string()),
            }
        });
        group.add(&hidden);
        page.add(&group);
        let shortcuts = adw::PreferencesGroup::builder().title("Atalhos").build();
        for (title, key) in [
            ("Zoom das miniaturas", "Ctrl + rolagem / Ctrl + + ou −"),
            ("Selecionar tudo", "Ctrl + A"),
            ("Editar caminho", "Ctrl + L"),
            ("Pesquisar", "Ctrl + F"),
            ("Atualizar", "F5"),
            ("Adicionar à fila", "Ctrl + Enter"),
        ] {
            let row = adw::ActionRow::builder().title(title).subtitle(key).build();
            shortcuts.add(&row);
        }
        page.add(&shortcuts);
        dialog.add(&page);
        dialog.present(Some(&self.window));
    }
    fn library_row(&self, path: PathBuf) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let button = gtk::Button::with_label(&name(&path));
        button.add_css_class("flat");
        button.set_hexpand(true);
        button.set_tooltip_text(Some(&path.to_string_lossy()));
        let u = self.clone();
        let p = path.clone();
        button.connect_clicked(move |_| u.navigate(Source::Fixed(Some(p.clone()))));
        row.append(&button);
        let remove = icon(
            "list-remove-symbolic",
            "Remover biblioteca (preserva arquivos)",
        );
        let u = self.clone();
        remove.connect_clicked(move |_| {
            let d = adw::AlertDialog::new(
                Some("Remover biblioteca?"),
                Some("Apenas o catálogo será removido. Os arquivos originais não serão alterados."),
            );
            d.add_response("cancel", "Cancelar");
            d.add_response("remove", "Remover");
            d.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
            let window = u.window.clone();
            let u = u.clone();
            let p = path.clone();
            d.connect_response(Some("remove"), move |_, _| {
                let u = u.clone();
                let p = p.clone();
                work(
                    move || result(Library::open().and_then(|mut l| l.forget(&p))),
                    move |r| match r {
                        Ok(()) => u.navigate(Source::Fixed(None)),
                        Err(e) => u.report(&e),
                    },
                );
            });
            d.present(Some(&window));
        });
        row.append(&remove);
        self.folders.append(&row);
    }
    fn folder_button(&self, title: &str, source: Source) {
        let button = gtk::Button::new();
        button.add_css_class("flat");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&gtk::Image::from_icon_name("folder-symbolic"));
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
        let selected = self.selected();
        self.grid.unselect_all();
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        let query = self.search.text().to_lowercase();
        let mut state = self.state.borrow_mut();
        state.shown = state
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.path.to_string_lossy().to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        self.grid
            .set_max_children_per_line(if state.list { 1 } else { 8 });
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
        for &i in &state.shown {
            let e = &state.entries[i];
            let card = gtk::Box::new(
                if state.list {
                    gtk::Orientation::Horizontal
                } else {
                    gtk::Orientation::Vertical
                },
                8,
            );
            card.add_css_class("design-card");
            card.set_size_request(if state.list { 300 } else { state.thumbnail + 8 }, -1);
            card.append(&picture(
                e.preview.as_deref(),
                if state.list { 56 } else { state.thumbnail },
            ));
            let meta = gtk::Box::new(gtk::Orientation::Vertical, 3);
            let title = label(&name(&e.path), "");
            title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            title.set_max_width_chars(19);
            title.set_tooltip_text(Some(&e.path.to_string_lossy()));
            meta.append(&title);
            let detail = if e.error.is_some() {
                "Arquivo inválido".into()
            } else {
                format!(
                    "{:.1} × {:.1} mm",
                    f64::from(e.width) / 10.,
                    f64::from(e.height) / 10.
                )
            };
            meta.append(&label(&detail, "dim-label"));
            if state.list {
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
                let mut paths = u.selected();
                if !paths.contains(&path) {
                    paths = vec![path.clone()];
                }
                let data = serde_json::to_string(&paths).ok()?;
                Some(gdk::ContentProvider::for_value(&data.to_value()))
            });
            card.add_controller(drag);
            self.grid.insert(&card, -1);
        }
        let count = state.shown.len();
        let restore = state
            .shown
            .iter()
            .enumerate()
            .filter_map(|(index, &i)| selected.contains(&state.entries[i].path).then_some(index))
            .collect::<Vec<_>>();
        drop(state);
        for index in restore {
            if let Some(child) = self.grid.child_at_index(index as i32) {
                self.grid.select_child(&child);
            }
        }
        self.count.set_text(&format!("{} matrizes", count));
    }
    fn selected(&self) -> Vec<PathBuf> {
        let state = self.state.borrow();
        self.grid
            .selected_children()
            .iter()
            .filter_map(|c| state.shown.get(c.index() as usize))
            .filter_map(|&i| state.entries.get(i))
            .filter(|e| e.error.is_none())
            .map(|e| e.path.clone())
            .collect()
    }
    fn busy(&self, value: bool) {
        self.state.borrow_mut().busy = value;
        self.add.set_sensitive(!value);
        self.send.set_sensitive(!value);
    }
    fn reload_queue(&self) {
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
        while let Some(child) = self.tray.first_child() {
            self.tray.remove(&child);
        }
        self.state.borrow_mut().jobs = jobs.iter().map(|j| j.id).collect();
        self.queue_title
            .set_text(&format!("Fila de transferências · {}", jobs.len()));
        if jobs.is_empty() {
            self.tray.insert(
                &label("Selecione matrizes e adicione à fila.", "dim-label"),
                -1,
            );
        }
        for job in jobs {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
            card.add_css_class("design-card");
            card.set_width_request(120);
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let id = label(&format!("#{}", job.id), "dim-label");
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
                top.append(&remove);
            } else if matches!(job.state.as_str(), "uncertain" | "acknowledged") {
                let review = icon("dialog-warning-symbolic", "Verificar recebimento");
                let ui = self.clone();
                let id = job.id;
                review.connect_clicked(move |_| ui.review(id));
                top.append(&review);
            }
            card.append(&top);
            card.append(&picture(job.preview.as_deref(), 76));
            let title = label(&job.name, "");
            title.set_max_width_chars(16);
            title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            card.append(&title);
            let status = match job.state.as_str() {
                "pending" => "Pendente",
                "sending" => "Enviando",
                "confirmed" | "operator-confirmed" => "Recebido",
                "failed" => "Falha",
                "acknowledged" => "Verificar",
                "uncertain" => "Incerto",
                _ => &job.state,
            };
            card.append(&label(status, "dim-label"));
            card.set_tooltip_text(Some(&format!("Destino: {}", job.host)));
            self.tray.insert(&card, -1);
        }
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
        if self.state.borrow().busy {
            return;
        }
        self.busy(true);
        self.report("Operação de transferência em andamento…");
        let ui = self.clone();
        work(task, move |out| {
            ui.busy(false);
            match out {
                Ok(()) => ui.report("Operação concluída"),
                Err(e) => ui.report(&e),
            }
            ui.reload_queue();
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
                "A transferência Brother aceita apenas PES. PEC está disponível para visualização.",
            );
            return;
        }
        let Some(device) = self.machines.selected() else {
            self.report("Cadastre e selecione uma máquina de destino.");
            return;
        };
        self.queue_action(move || {
            result(Queue::open().and_then(|mut q| q.add_batch(device.host, &device.id, &paths)))
        });
    }
    fn send(&self) {
        if self.state.borrow().busy {
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some("Enviar fila?"),
            Some(
                "As matrizes pendentes serão enviadas às máquinas registradas na fila, na ordem da fila. O envio para se houver resultado incerto.",
            ),
        );
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("send", "Enviar");
        dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
        let ui = self.clone();
        dialog.connect_response(Some("send"), move |_, _| {
            ui.queue_action(|| result(Queue::open().and_then(|q| q.run(None))))
        });
        dialog.present(Some(&self.window));
    }
    fn pin(&self) {
        let Source::Files(path) = self.state.borrow().source.clone() else {
            return;
        };
        self.report("Indexando biblioteca…");
        let ui = self.clone();
        work(
            move || result(Library::open().and_then(|mut db| db.scan(&path))),
            move |out| match out {
                Ok(_) => {
                    ui.fixed.set_active(true);
                    ui.navigate(Source::Fixed(None));
                }
                Err(e) => ui.report(&e),
            },
        );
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
                    let dest = path.clone();
                    let u = u.clone();
                    u.report("Indexando biblioteca…");
                    work(
                        move || result(Library::open().and_then(|mut db| db.scan(&path))),
                        move |r| match r {
                            Ok(_) => {
                                u.navigate(Source::Fixed(Some(dest.canonicalize().unwrap_or(dest))))
                            }
                            Err(e) => u.report(&e),
                        },
                    );
                } else {
                    u.navigate(Source::Files(path));
                }
            }
        });
    }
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
    sidebar.append(&scroll(&folders));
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
    content.append(&heading);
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
    path_stack.add_named(&crumb_row, Some("crumbs"));
    path_stack.add_named(&pathbar, Some("entry"));
    content.append(&path_stack);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Pesquisar matrizes (Ctrl+F)")
        .hexpand(true)
        .build();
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
    options.set_child(Some(&menu));
    view.set_popover(Some(&options));
    toolbar.append(&view);
    content.append(&toolbar);
    let count = label("0 matrizes", "dim-label");
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::Multiple)
        .min_children_per_line(1)
        .max_children_per_line(8)
        .column_spacing(8)
        .row_spacing(8)
        .homogeneous(true)
        .valign(gtk::Align::Start)
        .activate_on_single_click(false)
        .build();
    content.append(&scroll(&grid));
    right.set_start_child(Some(&content));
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
    queue.append(&controls);
    let tray = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::Multiple)
        .min_children_per_line(1)
        .max_children_per_line(12)
        .column_spacing(6)
        .homogeneous(true)
        .activate_on_single_click(false)
        .build();
    tray.set_valign(gtk::Align::Start);
    queue.append(
        &gtk::ScrolledWindow::builder()
            .child(&tray)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .vexpand(true)
            .build(),
    );
    let collapse = icon("pan-down-symbolic", "Recolher ou expandir fila");
    controls.prepend(&collapse);
    {
        let panel = queue.clone();
        let split = right.clone();
        let tray = tray.clone();
        collapse.connect_clicked(move |button| {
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
    window.set_content(Some(&root));
    let start =
        glib::user_special_dir(glib::UserDirectory::Documents).unwrap_or_else(glib::home_dir);
    let ui = Ui {
        window: window.clone(),
        state: Rc::new(RefCell::new(State {
            source: Source::Files(start.clone()),
            entries: vec![],
            shown: vec![],
            generation: 0,
            busy: false,
            list: false,
            thumbnail: 124,
            sort: 0,
            jobs: vec![],
            last_folder: start.clone(),
            preferences: Preferences::load().unwrap_or_default(),
            pending_file: None,
        })),
        folders,
        grid,
        search,
        heading,
        status,
        machines,
        pathbar,
        breadcrumbs,
        path_stack,
        tray,
        queue_title: title,
        count,
        add,
        send,
        files,
        fixed,
        parent,
        pin,
        refresh,
        choose,
    };
    macro_rules! on {
        ($widget:expr,$method:ident) => {{
            let u = ui.clone();
            $widget.connect_clicked(move |_| u.$method());
        }};
    }
    let drop = gtk::DropTarget::new(String::static_type(), gdk::DragAction::COPY);
    {
        let u = ui.clone();
        drop.connect_drop(move |_, value, _, _| {
            if let Ok(text) = value.get::<String>()
                && let Ok(paths) = serde_json::from_str::<Vec<PathBuf>>(&text)
                && !paths.is_empty()
                && paths.iter().all(|p| p.is_absolute())
            {
                u.enqueue_paths(paths);
                true
            } else {
                false
            }
        });
    }
    ui.tray.add_controller(drop);
    {
        let u = ui.clone();
        ui.grid.connect_child_activated(move |_, child| {
            let path = {
                let state = u.state.borrow();
                state
                    .shown
                    .get(child.index() as usize)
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
        select_all.connect_clicked(move |_| u.grid.select_all());
    }
    {
        let u = ui.clone();
        ui.pathbar.connect_activate(move |e| {
            let p = PathBuf::from(e.text().as_str());
            if p.is_absolute() && p.is_dir() {
                u.navigate(Source::Files(p));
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
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let editing = gtk::prelude::GtkWindowExt::focus(&u.window)
                .is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::Entry>());
            match (ctrl, key) {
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
                        u.grid.select_all();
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
    on!(ui.send, send);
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
            if let Source::Files(p) = s
                && let Some(parent) = p.parent()
            {
                u.navigate(Source::Files(parent.to_path_buf()));
            }
        });
    }
    {
        let u = ui.clone();
        ui.refresh.connect_clicked(move |_| {
            let s = u.state.borrow().source.clone();
            match s {
                Source::Fixed(Some(p)) => {
                    let ui = u.clone();
                    let dest = p.clone();
                    work(
                        move || result(Library::open().and_then(|mut db| db.scan(&p))),
                        move |r| match r {
                            Ok(_) => ui.navigate(Source::Fixed(Some(dest))),
                            Err(e) => ui.report(&e),
                        },
                    );
                }
                Source::Fixed(None) => {
                    let ui = u.clone();
                    ui.report("Atualizando bibliotecas…");
                    work(
                        move || {
                            result((|| {
                                let mut db = Library::open()?;
                                for p in db.roots()? {
                                    db.scan(&p)?;
                                }
                                Ok(())
                            })())
                        },
                        move |r| match r {
                            Ok(()) => ui.navigate(Source::Fixed(None)),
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
            if b.is_active() {
                let path = u.state.borrow().last_folder.clone();
                u.navigate(Source::Files(path));
            }
        });
    }
    {
        let u = ui.clone();
        ui.fixed.connect_toggled(move |b| {
            if b.is_active() {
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
        ui.grid.connect_selected_children_changed(move |_| {
            let n = u.grid.selected_children().len();
            if n > 0 {
                u.report(&format!("{n} matrizes selecionadas"));
            }
        });
    }
    let start = ui.state.borrow().source.clone();
    ui.navigate(start);
    ui.reload_queue();
    window.present();
}

pub fn run() -> std::process::ExitCode {
    let app = adw::Application::builder()
        .application_id("io.github.stitchhub.StitchHub")
        .build();
    app.connect_startup(|_|{
        let css=gtk::CssProvider::new();
        css.load_from_data(".sidebar { padding: 12px; background: @sidebar_bg_color; } .workspace { padding: 14px; } .queue-panel { padding: 12px; background: @view_bg_color; border-top: 1px solid @borders; } .statusbar { padding: 6px 12px; border-top: 1px solid @borders; } .tree-expander { min-width: 22px; min-height: 26px; padding: 0; } .tree-button { min-height: 26px; padding: 2px 5px; } .tree-current { background: alpha(@accent_bg_color,0.23); } .breadcrumb { padding: 4px 7px; } .machine-card image.success { color: @success_color; } .machine-card image.error { color: @error_color; } .machine-card { padding: 10px; border-radius: 12px; background: @card_bg_color; } .design-card { padding: 8px; border-radius: 9px; } flowboxchild { border-radius: 10px; }");
        if let Some(display)=gdk::Display::default(){gtk::style_context_add_provider_for_display(&display,&css,gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);}
    });
    app.connect_activate(build);
    if app.run() == glib::ExitCode::SUCCESS {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
