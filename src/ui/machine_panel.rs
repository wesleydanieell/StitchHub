use super::{clear, label, result, scroll, work};
use crate::devices::{self, Device};
use adw::prelude::*;
use gtk::glib;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{Arc, atomic::Ordering},
};

#[derive(Default)]
struct State {
    devices: Vec<Device>,
    active: Vec<String>,
    selected: Option<String>,
    verified: HashSet<String>,
    checking: HashSet<String>,
    unavailable: HashSet<String>,
    storage: HashMap<String, (u64, u64)>,
    last_recovery: HashMap<String, std::time::Instant>,
    last_checked: HashMap<String, std::time::Instant>,
    managing: bool,
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnectionState {
    Unknown,
    Checking,
    Available,
    Unavailable,
}

impl State {
    fn next_check(&self, now: std::time::Instant) -> Option<Device> {
        if self.managing || !self.checking.is_empty() {
            return None;
        }
        self.devices
            .iter()
            .filter(|d| self.active.contains(&d.id))
            .filter(|d| {
                self.last_checked.get(&d.id).is_none_or(|t| {
                    now.saturating_duration_since(*t) >= std::time::Duration::from_secs(30)
                })
            })
            .min_by_key(|d| {
                (
                    self.last_checked.get(&d.id),
                    self.selected.as_ref() != Some(&d.id),
                )
            })
            .cloned()
    }

    fn connection_state(&self, id: &str) -> ConnectionState {
        if self.verified.contains(id) {
            ConnectionState::Available
        } else if self.checking.contains(id) {
            ConnectionState::Checking
        } else if self.unavailable.contains(id) {
            ConnectionState::Unavailable
        } else {
            ConnectionState::Unknown
        }
    }

    fn connection_text(&self, id: &str) -> &'static str {
        match self.connection_state(id) {
            ConnectionState::Available => "Conectada na última consulta",
            ConnectionState::Checking => "Consultando…",
            ConnectionState::Unavailable => "Indisponível",
            ConnectionState::Unknown => "Não verificada",
        }
    }

    fn row_status(&self, id: &str) -> String {
        let role = if self.selected.as_deref() == Some(id) {
            "Destino selecionado"
        } else if self.active.iter().any(|a| a == id) {
            "Ativa"
        } else {
            "Cadastrada"
        };
        format!("{role} · {}", self.connection_text(id))
    }

    fn update_registry(
        &mut self,
        devices: Vec<Device>,
        active: Vec<String>,
        selected: Option<String>,
    ) {
        if self.selected != selected {
            if let Some(id) = &selected {
                self.last_checked.remove(id);
            }
            self.revision = self.revision.wrapping_add(1);
        }
        self.devices = devices;
        self.active = active;
        self.selected = selected;
        self.retain_registered();
    }

    fn retain_registered(&mut self) {
        let ids: HashSet<_> = self.devices.iter().map(|d| d.id.as_str()).collect();
        self.verified.retain(|id| ids.contains(id.as_str()));
        self.unavailable.retain(|id| ids.contains(id.as_str()));
        self.storage.retain(|id, _| ids.contains(id.as_str()));
        self.last_checked.retain(|id, _| self.active.contains(id));
        self.last_recovery.retain(|id, _| self.active.contains(id));
    }
}

type ProfileSignature = Vec<(
    String,
    String,
    std::net::Ipv4Addr,
    Option<crate::timing::Timing>,
    crate::hoops::Profile,
    bool,
)>;
type ChangeCallback = Rc<RefCell<Option<Box<dyn Fn()>>>>;

#[derive(Clone)]
pub(super) struct MachinePanel {
    pub widget: gtk::Button,
    title: gtk::Label,
    subtitle: gtk::Label,
    status: gtk::Label,
    storage: gtk::Label,
    image: gtk::Image,
    indicator: gtk::Image,
    spinner: gtk::Spinner,
    state: Rc<RefCell<State>>,
    window: glib::WeakRef<adw::ApplicationWindow>,
    changed: ChangeCallback,
    last_profiles: Rc<RefCell<ProfileSignature>>,
    last_connection: Rc<RefCell<Option<(String, ConnectionState)>>>,
    status_fade: Rc<RefCell<Option<adw::TimedAnimation>>>,
}

impl MachinePanel {
    pub fn new(window: &adw::ApplicationWindow) -> Self {
        let widget = gtk::Button::new();
        widget.add_css_class("machine-card");
        widget.set_hexpand(true);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let image = gtk::Image::from_icon_name("network-workgroup-symbolic");
        image.set_pixel_size(26);
        row.append(&image);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
        text.set_hexpand(true);
        let title = label("Nenhuma máquina selecionada", "heading");
        title.set_wrap(true);
        let subtitle = label("Procurar ou cadastrar máquina", "dim-label");
        subtitle.set_wrap(true);
        let status = label("", "caption");
        status.set_wrap(true);
        text.append(&title);
        text.append(&subtitle);
        let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        let indicator = gtk::Image::from_icon_name("dialog-question-symbolic");
        indicator.set_pixel_size(13);
        let spinner = gtk::Spinner::new();
        spinner.set_size_request(13, 13);
        spinner.set_visible(false);
        status_row.append(&indicator);
        status_row.append(&spinner);
        status_row.append(&status);
        text.append(&status_row);
        let storage = label("", "caption");
        storage.set_wrap(true);
        storage.set_visible(false);
        text.append(&storage);
        row.append(&text);
        row.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
        widget.set_child(Some(&row));
        let panel = Self {
            widget,
            title,
            subtitle,
            status,
            storage,
            image,
            indicator,
            spinner,
            state: Rc::new(RefCell::new(State::default())),
            window: window.downgrade(),
            changed: Rc::new(RefCell::new(None)),
            last_profiles: Rc::new(RefCell::new(vec![])),
            last_connection: Rc::new(RefCell::new(None)),
            status_fade: Rc::new(RefCell::new(None)),
        };
        let p = panel.clone();
        panel.widget.connect_clicked(move |_| p.open());
        panel.reload(true);
        // The callback owns no window; stop when the window is closed.
        let p = panel.clone();
        glib::timeout_add_local(std::time::Duration::from_secs(5), move || {
            if p.window.upgrade().is_none_or(|w| !w.is_visible()) {
                return glib::ControlFlow::Break;
            }
            p.check_next();
            glib::ControlFlow::Continue
        });
        panel
    }

    pub(super) fn registered(&self) -> Vec<Device> {
        self.state.borrow().devices.clone()
    }

    pub fn selected(&self) -> Option<Device> {
        let state = self.state.borrow();
        let id = state.selected.as_ref()?;
        state
            .devices
            .iter()
            .find(|d| &d.id == id && state.active.contains(id))
            .cloned()
    }

    pub(super) fn on_profiles_changed(&self, callback: impl Fn() + 'static) {
        *self.changed.borrow_mut() = Some(Box::new(callback));
    }
    fn notify_profiles(&self) {
        let state = self.state.borrow();
        let signature = state
            .devices
            .iter()
            .map(|d| {
                (
                    d.id.clone(),
                    d.name.clone(),
                    d.host,
                    d.timing,
                    d.profile(),
                    state.selected.as_ref() == Some(&d.id),
                )
            })
            .collect::<Vec<_>>();
        drop(state);
        if *self.last_profiles.borrow() != signature {
            *self.last_profiles.borrow_mut() = signature;
            if let Some(callback) = self.changed.borrow().as_ref() {
                callback();
            }
        }
    }

    fn reload(&self, check: bool) {
        let p = self.clone();
        work(
            || {
                result((|| {
                    Ok((devices::list()?, devices::active()?, devices::selected()?))
                })())
            },
            move |r| match r {
                Ok((devices, active, selected)) => {
                    let mut s = p.state.borrow_mut();
                    s.update_registry(devices, active, selected);
                    drop(s);
                    p.render();
                    if check {
                        p.check_next();
                    }
                }
                Err(e) => p.status.set_text(&e),
            },
        );
    }

    fn render(&self) {
        if let Some(d) = self.selected() {
            let s = self.state.borrow();
            self.title.set_text(&d.name);
            self.subtitle.set_text(&format!(
                "{} · {} × {} mm",
                d.host,
                f64::from(d.width) / 10.,
                f64::from(d.height) / 10.
            ));
            self.subtitle.set_tooltip_text(Some(&details(&d)));
            let connection = s.connection_state(&d.id);
            let changed =
                self.last_connection.borrow().as_ref() != Some(&(d.id.clone(), connection));
            let (text, icon, class) = match connection {
                ConnectionState::Checking => (
                    "Consultando…",
                    "network-transmit-receive-symbolic",
                    "dim-label",
                ),
                ConnectionState::Available => ("Disponível", "emblem-ok-symbolic", "success"),
                ConnectionState::Unavailable => {
                    ("Indisponível", "network-offline-symbolic", "error")
                }
                ConnectionState::Unknown => {
                    ("Não verificada", "dialog-question-symbolic", "dim-label")
                }
            };
            if changed {
                if let Some(animation) = self.status_fade.borrow_mut().take() {
                    animation.skip();
                }
                *self.last_connection.borrow_mut() = Some((d.id.clone(), connection));
                let checking = connection == ConnectionState::Checking;
                self.indicator.set_visible(!checking);
                self.spinner.set_visible(checking);
                if checking {
                    self.spinner.start();
                } else {
                    self.spinner.stop();
                }
                for class in ["success", "warning", "error", "dim-label"] {
                    self.indicator.remove_css_class(class);
                }
                self.indicator.set_icon_name(Some(icon));
                self.indicator.add_css_class(class);
            }
            let text = if s.active.len() > 1 {
                format!("{text} · {} ativas", s.active.len())
            } else {
                text.to_owned()
            };
            if self.status.text() != text {
                self.status.set_text(&text);
            }
            // Do not fade warnings or repeat the animation on routine polls.
            if changed && connection == ConnectionState::Available {
                *self.status_fade.borrow_mut() = Some(super::fade_in(&self.status));
            }
            let storage = s.storage.get(&d.id).filter(|_| s.verified.contains(&d.id));
            self.storage.set_visible(s.verified.contains(&d.id));
            self.storage.set_text(&storage.map_or_else(
                || "Armazenamento não consultado".into(),
                |(free, total)| storage_text(*free, *total),
            ));
            self.storage.set_tooltip_text(Some("Espaço livre informado na última consulta; o envio verifica novamente a capacidade."));

            self.status.set_tooltip_text(Some(
                "Estado da última consulta. A identidade é validada novamente antes de cada envio.",
            ));
            self.image.set_icon_name(Some("network-workgroup-symbolic"));
        } else {
            if let Some(animation) = self.status_fade.borrow_mut().take() {
                animation.skip();
            }
            self.last_connection.borrow_mut().take();
            self.spinner.stop();
            self.spinner.set_visible(false);
            self.title.set_text("Nenhuma máquina selecionada");
            self.subtitle.set_text("Procurar ou cadastrar máquina");
            self.status.set_text("");
            self.storage.set_visible(false);
            self.indicator.set_visible(false);
            self.image.set_icon_name(Some("network-offline-symbolic"));
        }
        self.notify_profiles();
    }

    fn mark_verified(&self, devices: &[Device]) {
        let mut s = self.state.borrow_mut();
        for d in devices {
            s.verified.insert(d.id.clone());
            s.unavailable.remove(&d.id);
            if let Some(old) = s.devices.iter_mut().find(|old| old.id == d.id) {
                *old = d.clone();
            }
        }
    }
    fn check_next(&self) {
        if self.window.upgrade().is_none_or(|w| !w.is_visible()) {
            return;
        }
        let now = std::time::Instant::now();
        let (d, recover, revision, storage) = {
            let mut state = self.state.borrow_mut();
            let Some(d) = state.next_check(now) else {
                return;
            };
            state.checking.insert(d.id.clone());
            state.last_checked.insert(d.id.clone(), now);
            let recover = state.last_recovery.get(&d.id).is_none_or(|t| {
                now.saturating_duration_since(*t) >= std::time::Duration::from_secs(120)
            });
            if recover {
                state.last_recovery.insert(d.id.clone(), now);
            }
            let storage = state.selected.as_ref() == Some(&d.id);
            (d, recover, state.revision, storage)
        };
        self.render();
        let p = self.clone();
        let id = d.id.clone();
        let old_host = d.host;
        work(
            move || result(devices::poll(&d, recover, storage)),
            move |r| {
                let mut s = p.state.borrow_mut();
                s.checking.remove(&id);
                let current = s.revision == revision
                    && s.active.contains(&id)
                    && s.devices.iter().any(|d| d.id == id && d.host == old_host);
                if current {
                    s.last_checked.insert(id.clone(), std::time::Instant::now());
                    match r {
                        Ok(status) => {
                            s.verified.insert(id.clone());
                            s.unavailable.remove(&id);
                            if let Some(d) = s.devices.iter_mut().find(|d| d.id == id) {
                                *d = status.device;
                            }
                            if let Some(storage) = status.storage {
                                s.storage.insert(
                                    id.clone(),
                                    (storage.upload_freesize, storage.upload_size),
                                );
                            } else if storage {
                                s.storage.remove(&id);
                            }
                        }
                        Err(e) => {
                            s.verified.remove(&id);
                            s.unavailable.insert(id.clone());
                            s.storage.remove(&id);
                            eprintln!("Machine check: {e}");
                        }
                    }
                }
                drop(s);
                p.render();
                p.check_next();
            },
        );
    }

    fn open(&self) {
        let s = self.state.borrow();
        let mut active = s
            .devices
            .iter()
            .filter(|d| s.active.contains(&d.id))
            .cloned()
            .collect::<Vec<_>>();
        active.sort_by_key(|d| {
            (
                s.selected.as_ref() != Some(&d.id),
                !s.verified.contains(&d.id),
                d.name.to_lowercase(),
            )
        });
        drop(s);
        if active.is_empty() {
            self.manager();
            return;
        }
        let popover = gtk::Popover::new();
        popover.set_parent(&self.widget);
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 4);
        menu.set_margin_top(6);
        menu.set_margin_bottom(6);
        menu.set_margin_start(6);
        menu.set_margin_end(6);
        menu.append(&label("Máquina de destino", "heading"));
        let selected = self.selected().map(|d| d.id);
        for d in active {
            let button = gtk::Button::new();
            button.add_css_class("flat");
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.append(&gtk::Image::from_icon_name(
                if selected.as_ref() == Some(&d.id) {
                    "object-select-symbolic"
                } else {
                    "network-workgroup-symbolic"
                },
            ));
            let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
            text.append(&label(&d.name, ""));
            text.append(&label(
                &format!(
                    "{} · {}",
                    d.host,
                    self.state.borrow().connection_text(&d.id)
                ),
                "dim-label",
            ));
            row.append(&text);
            button.set_child(Some(&row));
            button.set_sensitive(selected.as_ref() != Some(&d.id));
            let p = self.clone();
            let pop = popover.clone();
            button.connect_clicked(move |_| {
                pop.popdown();
                let p = p.clone();
                let id = d.id.clone();
                work(
                    move || result(devices::select(&id)),
                    move |r| match r {
                        Ok(()) => p.reload(true),
                        Err(e) => p.status.set_text(&e),
                    },
                );
            });
            menu.append(&button);
        }
        menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let manage = gtk::Button::with_label("Procurar e gerenciar máquinas…");
        manage.add_css_class("flat");
        let p = self.clone();
        let pop = popover.clone();
        manage.connect_clicked(move |_| {
            pop.popdown();
            p.manager();
        });
        menu.append(&manage);
        popover.set_child(Some(&menu));
        popover.connect_closed(|p| p.unparent());
        popover.popup();
    }

    fn manager(&self) {
        let Some(parent) = self.window.upgrade() else {
            return;
        };
        let dialog = adw::Window::builder()
            .title("Máquinas de bordado")
            .transient_for(&parent)
            .modal(true)
            .default_width(580)
            .default_height(520)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&adw::HeaderBar::new());
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        body.set_margin_top(18);
        body.set_margin_bottom(18);
        body.set_margin_start(18);
        body.set_margin_end(18);
        let heading = label("Máquinas de bordado", "title-2");
        body.append(&heading);
        let hint = label(
            "Conecte várias máquinas e escolha uma como destino da fila.",
            "dim-label",
        );
        hint.set_wrap(true);
        body.append(&hint);
        let scan = gtk::Button::with_label("Procurar máquinas na rede");
        scan.add_css_class("suggested-action");
        let scan_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        scan.set_hexpand(true);
        scan_row.append(&scan);
        let cancel_scan = gtk::Button::with_label("Cancelar");
        cancel_scan.set_visible(false);
        scan_row.append(&cancel_scan);
        body.append(&scan_row);
        let progress = gtk::ProgressBar::new();
        progress.set_show_text(true);
        progress.set_visible(false);
        body.append(&progress);
        let notice = label("", "dim-label");
        notice.set_wrap(true);
        body.append(&notice);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        body.append(&scroll(&list));
        body.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        body.append(&label("Adicionar por endereço IP", "heading"));
        let manual = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let address = gtk::Entry::builder()
            .placeholder_text("Endereço IPv4 da máquina")
            .hexpand(true)
            .build();
        if let Ok(ip) = std::env::var("STITCHHUB_MACHINE") {
            address.set_text(&ip);
        }
        let add = gtk::Button::with_label("Verificar e adicionar");
        manual.append(&address);
        manual.append(&add);
        body.append(&manual);
        root.append(&body);
        dialog.set_content(Some(&root));
        let manager = Manager {
            panel: self.clone(),
            list,
            notice,
            scan,
            cancel_scan,
            progress,
            scanning: Rc::new(RefCell::new(None)),
            add,
            address,
        };
        let m = manager.clone();
        manager.scan.connect_clicked(move |_| m.scan());
        let m = manager.clone();
        manager
            .cancel_scan
            .connect_clicked(move |_| m.cancel_discovery());
        let m = manager.clone();
        dialog.connect_close_request(move |_| {
            m.cancel_discovery();
            glib::Propagation::Proceed
        });
        let m = manager.clone();
        manager.add.connect_clicked(move |_| m.add());
        let m = manager.clone();
        manager.address.connect_activate(move |_| m.add());
        manager.refresh();
        dialog.present();
    }
}

fn storage_text(free: u64, total: u64) -> String {
    format!(
        "{:.2} / {:.2} MiB livres",
        free as f64 / 1048576.,
        total as f64 / 1048576.
    )
}

fn details(d: &Device) -> String {
    if d.width > 0 && d.height > 0 {
        format!(
            "{} · {}\n{:.1} × {:.1} mm · FW {}",
            d.host,
            if d.profile() == crate::hoops::Profile::Bp1530l {
                "BP1530L"
            } else {
                "Modelo não identificado"
            },
            f64::from(d.width) / 10.,
            f64::from(d.height) / 10.,
            d.firmware
        )
    } else {
        d.host.to_string()
    }
}

#[derive(Clone)]
struct Manager {
    panel: MachinePanel,
    list: gtk::Box,
    notice: gtk::Label,
    scan: gtk::Button,
    cancel_scan: gtk::Button,
    progress: gtk::ProgressBar,
    scanning: Rc<RefCell<Option<Arc<devices::ScanProgress>>>>,
    add: gtk::Button,
    address: gtk::Entry,
}

impl Manager {
    fn busy(&self, busy: bool) {
        {
            let mut state = self.panel.state.borrow_mut();
            if busy && !state.managing {
                state.revision = state.revision.wrapping_add(1);
                state.last_checked.clear();
            }
            state.managing = busy;
        }
        self.scan.set_sensitive(!busy);
        self.add.set_sensitive(!busy);
        self.address.set_sensitive(!busy);
        self.list.set_sensitive(!busy);
    }
    fn refresh(&self) {
        self.busy(true);
        let m = self.clone();
        work(
            || {
                result((|| {
                    Ok((devices::list()?, devices::active()?, devices::selected()?))
                })())
            },
            move |r| {
                m.busy(false);
                match r {
                    Ok((devices, active, selected)) => {
                        {
                            let mut s = m.panel.state.borrow_mut();
                            s.update_registry(devices.clone(), active.clone(), selected.clone());
                        }
                        m.panel.render();
                        m.panel.check_next();
                        clear(&m.list);
                        if devices.is_empty() {
                            m.list.append(&label(
                                "Nenhuma máquina cadastrada. Procure na rede ou informe o IP.",
                                "dim-label",
                            ));
                        }
                        for d in devices {
                            m.row(d, &active, selected.as_deref());
                        }
                    }
                    Err(e) => m.notice.set_text(&e),
                }
            },
        );
    }
    fn row(&self, d: Device, active: &[String], selected: Option<&str>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.add_css_class("machine-card");
        let image = gtk::Image::from_icon_name("network-workgroup-symbolic");
        image.set_pixel_size(28);
        row.append(&image);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 3);
        text.set_hexpand(true);
        text.append(&label(&d.name, "heading"));
        let detail = label(&details(&d), "dim-label");
        detail.set_wrap(true);
        text.append(&detail);
        let enabled = active.contains(&d.id);
        let status = label(&self.panel.state.borrow().row_status(&d.id), "caption");
        text.append(&status);
        // Refresh labels in-place while the dialog is open; don't recreate
        // rows during a click, or replace a focused button.
        let weak_status = status.downgrade();
        let weak_detail = detail.downgrade();
        let state = Rc::downgrade(&self.panel.state);
        let id = d.id.clone();
        glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
            let (Some(status), Some(detail), Some(state)) = (
                weak_status.upgrade(),
                weak_detail.upgrade(),
                state.upgrade(),
            ) else {
                return glib::ControlFlow::Break;
            };
            if status.root().is_none() {
                return glib::ControlFlow::Break;
            }
            let state = state.borrow();
            if let Some(device) = state.devices.iter().find(|d| d.id == id) {
                status.set_text(&state.row_status(&id));
                detail.set_text(&details(device));
            }
            glib::ControlFlow::Continue
        });
        let estimate = label(
            &d.timing.map_or_else(
                || "Estimativa não configurada".into(),
                |p| format!("{} ppm · {} s/troca", p.ppm, p.change_seconds),
            ),
            "caption",
        );
        estimate.set_wrap(true);
        text.append(&estimate);
        row.append(&text);
        let actions = gtk::Box::new(gtk::Orientation::Vertical, 4);
        actions.set_valign(gtk::Align::Center);
        let choose = gtk::Button::with_label(if enabled { "Selecionar" } else { "Conectar" });
        choose.set_sensitive(selected != Some(d.id.as_str()));
        choose.add_css_class("suggested-action");
        let m = self.clone();
        let target = d.clone();
        choose.connect_clicked(move |_| {
            if enabled {
                let id = target.id.clone();
                m.change(move || result(devices::select(&id)));
            } else {
                let m = m.clone();
                let target = m
                    .panel
                    .registered()
                    .into_iter()
                    .find(|d| d.id == target.id)
                    .unwrap_or_else(|| target.clone());
                m.busy(true);
                m.notice.set_text("Verificando máquina…");
                work(
                    move || {
                        result((|| {
                            let verified = devices::recheck(&target)?;
                            devices::select(&verified.id)?;
                            Ok(verified)
                        })())
                    },
                    move |r| m.verified(r),
                );
            }
        });
        actions.append(&choose);
        if enabled {
            let check = gtk::Button::with_label("Verificar");
            let m = self.clone();
            let target = d.clone();
            check.connect_clicked(move |_| {
                let m = m.clone();
                let target = m
                    .panel
                    .registered()
                    .into_iter()
                    .find(|d| d.id == target.id)
                    .unwrap_or_else(|| target.clone());
                let id = target.id.clone();
                m.busy(true);
                m.notice.set_text("Verificando conexão…");
                work(
                    move || {
                        result((|| {
                            let found = devices::recheck(&target)?;
                            Ok(found)
                        })())
                    },
                    move |r| {
                        match r {
                            Ok(d) => {
                                m.panel.mark_verified(&[d]);
                                m.notice.set_text("Conexão verificada.");
                            }
                            Err(e) => {
                                let mut s = m.panel.state.borrow_mut();
                                s.verified.remove(&id);
                                s.storage.remove(&id);
                                s.unavailable.insert(id);
                                m.notice.set_text(&e);
                            }
                        }
                        m.refresh();
                    },
                );
            });
            actions.append(&check);
        }

        let timing = gtk::Button::with_label("Estimativa");
        let m = self.clone();
        let device = d.clone();
        timing.connect_clicked(move |_| m.configure_timing(&device));
        actions.append(&timing);
        let secondary = gtk::Button::with_label(if enabled { "Desconectar" } else { "Esquecer" });
        let m = self.clone();
        let id = d.id.clone();
        secondary.connect_clicked(move |_| {
            let id = id.clone();
            m.change(move || {
                result(if enabled {
                    devices::disconnect(&id)
                } else {
                    devices::forget(&id)
                })
            });
        });
        actions.append(&secondary);
        row.append(&actions);
        self.list.append(&row);
    }
    fn configure_timing(&self, device: &Device) {
        let dialog = adw::AlertDialog::new(
            Some("Tempo estimado de bordado"),
            Some(
                "Configure a velocidade efetiva média da máquina e a duração de uma troca de linha. A referência inicial é 600 ppm e 30 segundos, não uma medição.",
            ),
        );
        let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let profile = device.timing.unwrap_or(crate::timing::Timing::REFERENCE);
        let speed = gtk::SpinButton::with_range(1., 5000., 25.);
        speed.set_value(f64::from(profile.ppm));
        let change = gtk::SpinButton::with_range(0., 3600., 5.);
        change.set_value(f64::from(profile.change_seconds));
        form.append(&label("Pontos por minuto (média)", "dim-label"));
        form.append(&speed);
        form.append(&label("Segundos por troca de linha", "dim-label"));
        form.append(&change);
        dialog.set_extra_child(Some(&form));
        dialog.add_response("cancel", "Cancelar");
        dialog.add_response("disable", "Desativar");
        dialog.add_response("save", "Salvar");
        dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let m = self.clone();
        let id = device.id.clone();
        dialog.connect_response(None, move |_, response| {
            if !matches!(response, "save" | "disable") {
                return;
            }
            let profile = (response == "save").then(|| crate::timing::Timing {
                ppm: speed.value_as_int() as u32,
                change_seconds: change.value_as_int() as u32,
            });
            let id = id.clone();
            m.change(move || result(devices::set_timing(&id, profile)));
        });
        dialog.present(Some(&self.list));
    }

    fn change(&self, task: impl FnOnce() -> super::Outcome<()> + Send + 'static) {
        self.busy(true);
        let m = self.clone();
        work(task, move |r| {
            match r {
                Ok(()) => m.notice.set_text("Seleção atualizada."),
                Err(e) => m.notice.set_text(&e),
            }
            m.refresh();
        });
    }
    fn verified(&self, r: super::Outcome<Device>) {
        match r {
            Ok(d) => {
                self.panel.mark_verified(&[d]);
                self.notice.set_text("Máquina verificada e selecionada.");
            }
            Err(e) => self.notice.set_text(&e),
        }
        self.refresh();
    }
    fn add(&self) {
        if !self.add.is_sensitive() {
            return;
        }
        let Ok(host) = self.address.text().parse() else {
            self.notice.set_text("Informe um endereço IPv4 válido.");
            return;
        };
        self.busy(true);
        self.notice.set_text("Verificando endereço…");
        let m = self.clone();
        work(
            move || {
                result((|| {
                    let d = devices::verify(host)?;
                    devices::select(&d.id)?;
                    Ok(d)
                })())
            },
            move |r| m.verified(r),
        );
    }
    fn cancel_discovery(&self) {
        if let Some(scan) = self.scanning.borrow().as_ref() {
            scan.cancelled.store(true, Ordering::Relaxed);
            self.cancel_scan.set_sensitive(false);
            self.notice.set_text("Cancelando busca…");
        }
    }
    fn scan(&self) {
        if self.scanning.borrow().is_some() {
            return;
        }
        self.busy(true);
        let progress = Arc::new(devices::ScanProgress::default());
        *self.scanning.borrow_mut() = Some(progress.clone());
        self.cancel_scan.set_visible(true);
        self.cancel_scan.set_sensitive(true);
        self.progress.set_visible(true);
        self.progress.set_fraction(0.);
        self.progress.set_text(Some("Preparando busca…"));
        let weak = self.progress.downgrade();
        let scan = progress.clone();
        let active = Rc::downgrade(&self.scanning);
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            let (Some(bar), Some(active)) = (weak.upgrade(), active.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if active
                .borrow()
                .as_ref()
                .is_none_or(|p| !Arc::ptr_eq(p, &scan))
            {
                return glib::ControlFlow::Break;
            }
            let total = scan.total.load(Ordering::Relaxed);
            let checked = scan.checked.load(Ordering::Relaxed);
            let replies = scan.replies.load(Ordering::Relaxed);
            if total > 0 {
                bar.set_fraction(checked as f64 / total as f64);
                bar.set_text(Some(&format!(
                    "{checked}/{total} endereços · {replies} respostas"
                )));
            } else {
                bar.pulse();
            }
            glib::ControlFlow::Continue
        });
        self.notice.set_text("Procurando máquinas na rede local…");
        let m = self.clone();
        work(
            move || result(devices::scan_local(&progress)),
            move |r| {
                m.scanning.borrow_mut().take();
                m.cancel_scan.set_visible(false);
                m.progress.set_visible(false);
                match r {
                    Ok(Some(scan)) => {
                        let found = scan.found;
                        {
                            let mut state = m.panel.state.borrow_mut();
                            state.verified.clear();
                            state.storage.clear();
                            state.unavailable = state
                                .active
                                .iter()
                                .filter(|id| !found.iter().any(|d| &d.id == *id))
                                .cloned()
                                .collect();
                        }
                        m.panel.mark_verified(&found);
                        m.notice.set_text(&format!(
                            "{} máquina(s) encontradas. {}",
                            found.len(),
                            if scan.ambiguous > 0 {
                                format!("{} identidade(s) ambíguas ignoradas.", scan.ambiguous)
                            } else {
                                "Selecione as que deseja utilizar.".into()
                            }
                        ));
                    }
                    Ok(None) => m
                        .notice
                        .set_text("Busca cancelada. Nenhum cadastro alterado."),
                    Err(e) => m.notice.set_text(&e),
                }
                m.refresh();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(id: &str) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            host: "10.42.1.24".parse().unwrap(),
            firmware: String::new(),
            width: 1600,
            height: 2600,
            model: 56,
            timing: None,
        }
    }
    #[test]
    fn connection_state_preserves_verified_status_during_polling() {
        let mut state = State::default();
        assert_eq!(state.connection_state("a"), ConnectionState::Unknown);
        state.checking.insert("a".into());
        assert_eq!(state.connection_state("a"), ConnectionState::Checking);
        state.verified.insert("a".into());
        assert_eq!(state.connection_state("a"), ConnectionState::Available);
        state.checking.insert("b".into());
        assert_eq!(state.connection_state("a"), ConnectionState::Available);
        state.checking.remove("a");
        state.verified.remove("a");
        state.unavailable.insert("a".into());
        assert_eq!(state.connection_state("a"), ConnectionState::Unavailable);
        state.checking.insert("a".into());
        assert_eq!(state.connection_state("a"), ConnectionState::Checking);
    }

    #[test]
    fn destination_switch_requests_fresh_check_and_invalidates_old_results() {
        let now = std::time::Instant::now();
        let mut state = State {
            devices: vec![device("a"), device("b")],
            active: vec!["a".into(), "b".into()],
            selected: Some("a".into()),
            ..Default::default()
        };
        state.last_checked.insert("a".into(), now);
        state.last_checked.insert("b".into(), now);
        let revision = state.revision;
        state.update_registry(
            vec![device("a"), device("b")],
            vec!["a".into(), "b".into()],
            Some("b".into()),
        );
        assert_ne!(revision, state.revision);
        assert_eq!(state.next_check(now).unwrap().id, "b");
        assert_eq!(
            state.row_status("b"),
            "Destino selecionado · Não verificada"
        );
        state.verified.insert("b".into());
        assert_eq!(
            state.row_status("b"),
            "Destino selecionado · Conectada na última consulta"
        );
    }

    #[test]
    fn monitoring_prioritizes_selected_then_oldest_due_active_device() {
        let now = std::time::Instant::now();
        let mut state = State {
            devices: vec![device("a"), device("b"), device("c")],
            active: vec!["a".into(), "b".into()],
            selected: Some("b".into()),
            ..Default::default()
        };
        assert_eq!(state.next_check(now).unwrap().id, "b");
        state.last_checked.insert("b".into(), now);
        assert_eq!(state.next_check(now).unwrap().id, "a");
        state.checking.insert("a".into());
        assert!(state.next_check(now).is_none());
        state.checking.clear();
        state.last_checked.insert("a".into(), now);
        assert!(state.next_check(now).is_none());
        state.managing = true;
        let later = now + std::time::Duration::from_secs(31);
        assert!(state.next_check(later).is_none());
        state.managing = false;
        state
            .last_checked
            .insert("a".into(), now - std::time::Duration::from_secs(1));
        assert_eq!(state.next_check(later).unwrap().id, "a");
        state.active.retain(|id| id != "a");
        state.retain_registered();
        assert!(!state.last_checked.contains_key("a"));
        assert_eq!(state.next_check(later).unwrap().id, "b");
    }
}
