use super::{clear, label, result, scroll, work};
use crate::devices::{self, Device};
use adw::prelude::*;
use gtk::glib;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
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
}

type ProfileSignature = Vec<(
    String,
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
        };
        let p = panel.clone();
        panel.widget.connect_clicked(move |_| p.open());
        panel.reload(true);
        // The callback owns no window; stop when the window is closed.
        let p = panel.clone();
        glib::timeout_add_local(std::time::Duration::from_secs(30), move || {
            if p.window.upgrade().is_none_or(|w| !w.is_visible()) {
                return glib::ControlFlow::Break;
            }
            p.check_selected();
            glib::ControlFlow::Continue
        });
        panel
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
                    s.devices = devices;
                    s.active = active;
                    s.selected = selected;
                    drop(s);
                    p.render();
                    if check {
                        p.check_selected();
                    }
                }
                Err(e) => p.status.set_text(&e),
            },
        );
    }

    fn render(&self) {
        for class in ["success", "warning", "error", "dim-label"] {
            self.indicator.remove_css_class(class);
        }
        self.spinner.stop();
        self.spinner.set_visible(false);
        if let Some(d) = self.selected() {
            let s = self.state.borrow();
            self.title.set_text(&d.name);
            self.subtitle.set_text(&details(&d));
            self.indicator.set_visible(true);
            let (text, icon, class) = if s.checking.contains(&d.id) && !s.verified.contains(&d.id) {
                self.indicator.set_visible(false);
                self.spinner.set_visible(true);
                self.spinner.start();
                (
                    "Consultando…",
                    "network-transmit-receive-symbolic",
                    "dim-label",
                )
            } else if s.verified.contains(&d.id) {
                ("Conectada", "emblem-ok-symbolic", "success")
            } else if s.unavailable.contains(&d.id) {
                ("Indisponível", "network-offline-symbolic", "error")
            } else {
                ("Não verificada", "dialog-question-symbolic", "dim-label")
            };
            self.indicator.set_icon_name(Some(icon));
            self.indicator.add_css_class(class);
            let text = if s.active.len() > 1 {
                format!("{text} · {} ativas", s.active.len())
            } else {
                text.to_owned()
            };
            self.status.set_text(&text);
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
    fn check_selected(&self) {
        let Some(d) = self.selected() else {
            return;
        };
        // One monitor operation at a time, including during destination switches.
        if !self.state.borrow().checking.is_empty() {
            return;
        }
        let recover = {
            let mut state = self.state.borrow_mut();
            state.checking.insert(d.id.clone());
            let recover = state
                .last_recovery
                .get(&d.id)
                .is_none_or(|time| time.elapsed() >= std::time::Duration::from_secs(120));
            if recover {
                state
                    .last_recovery
                    .insert(d.id.clone(), std::time::Instant::now());
            }
            recover
        };
        self.render();
        let p = self.clone();
        let id = d.id.clone();
        let old_host = d.host;
        // Try neighbouring LAN addresses only after a direct failure. Never
        // auto-register an unknown machine or perform an unattended subnet sweep.
        work(
            move || result(devices::poll(&d, recover)),
            move |r| {
                let mut s = p.state.borrow_mut();
                s.checking.remove(&id);
                if !s.active.contains(&id)
                    || !s.devices.iter().any(|d| d.id == id && d.host == old_host)
                {
                    return;
                }
                match r {
                    Ok(status) => {
                        s.verified.insert(id.clone());
                        s.unavailable.remove(&id);
                        if let Some(d) = s.devices.iter_mut().find(|d| d.id == id) {
                            *d = status.device;
                        }
                        if let Some(storage) = status.storage {
                            s.storage
                                .insert(id.clone(), (storage.upload_freesize, storage.upload_size));
                        } else {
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
                let changed = s.selected.as_deref() != Some(id.as_str());
                drop(s);
                p.render();
                if changed {
                    p.check_selected();
                }
            },
        );
    }

    fn open(&self) {
        let s = self.state.borrow();
        let active = s
            .devices
            .iter()
            .filter(|d| s.active.contains(&d.id))
            .cloned()
            .collect::<Vec<_>>();
        drop(s);
        if active.len() < 2 {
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
            text.append(&label(&d.host.to_string(), "dim-label"));
            row.append(&text);
            button.set_child(Some(&row));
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
        body.append(&scan);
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
            add,
            address,
        };
        let m = manager.clone();
        manager.scan.connect_clicked(move |_| m.scan());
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
    add: gtk::Button,
    address: gtk::Entry,
}

impl Manager {
    fn busy(&self, busy: bool) {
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
                            s.devices = devices.clone();
                            s.active = active.clone();
                            s.selected = selected.clone();
                        }
                        m.panel.render();
                        m.panel.check_selected();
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
        let (verified, unavailable, checking) = {
            let s = self.panel.state.borrow();
            (
                s.verified.contains(&d.id),
                s.unavailable.contains(&d.id),
                s.checking.contains(&d.id),
            )
        };
        let status = if selected == Some(d.id.as_str()) {
            "Destino selecionado"
        } else if enabled {
            "Ativa"
        } else {
            "Cadastrada"
        };
        text.append(&label(
            &format!(
                "{status} · {}",
                if checking {
                    "Consultando…"
                } else if verified {
                    "Conectada na última consulta"
                } else if unavailable {
                    "Indisponível"
                } else {
                    "Não verificada"
                }
            ),
            "caption",
        ));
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
                let target = target.clone();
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
                let target = target.clone();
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
    fn scan(&self) {
        self.busy(true);
        self.notice.set_text("Procurando máquinas na rede local…");
        let m = self.clone();
        work(
            || result(devices::scan_local()),
            move |r| {
                match r {
                    Ok(found) => {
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
                            "{} máquina(s) encontradas. Selecione as que deseja utilizar.",
                            found.len()
                        ));
                    }
                    Err(e) => m.notice.set_text(&e),
                }
                m.refresh();
            },
        );
    }
}
