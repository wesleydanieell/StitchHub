use super::{Ui, label};
use crate::{
    hoops::{Hoop, Profile},
    planning::{Reference, valid_custom},
};
use adw::prelude::*;
use std::{cell::RefCell, rc::Rc};

fn save(ui: &Ui, edit: impl FnOnce(&mut crate::planning::Settings)) {
    let mut pref = ui.state.borrow().preferences.clone();
    edit(&mut pref.planning);
    match pref.save() {
        Ok(()) => {
            ui.state.borrow_mut().preferences = pref;
            ui.sync_inspector();
            if !ui.state.borrow().busy {
                ui.reload_queue();
            }
        }
        Err(e) => ui.report(&e.to_string()),
    }
}
pub(super) fn group(ui: &Ui) -> adw::PreferencesGroup {
    let group=adw::PreferencesGroup::builder().title("Máquina de referência")
        .description("Define bastidores e estimativas do catálogo. Não altera a máquina de destino nem os limites de envio.").build();
    let devices = ui.machines.registered();
    let mut choices = vec![Reference::Automatic];
    let mut names = vec!["Automático · máquina de destino".to_owned()];
    for model in Profile::MODELS {
        choices.push(Reference::Model(model));
        names.push(model.name().into());
    }
    for device in devices {
        choices.push(Reference::Device(device.id));
        names.push(format!("{} · {}", device.name, device.host));
    }
    let current = ui.state.borrow().preferences.planning.reference.clone();
    if !choices.contains(&current) {
        choices.push(current.clone());
        names.push("Máquina salva indisponível".into());
    }
    let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
    let combo = adw::ComboRow::builder()
        .title("Perfil global")
        .model(&gtk::StringList::new(&refs))
        .selected(choices.iter().position(|c| c == &current).unwrap_or(0) as u32)
        .build();
    let u = ui.clone();
    combo.connect_selected_notify(move |row| {
        if let Some(choice) = choices.get(row.selected() as usize) {
            save(&u, |s| s.reference = choice.clone());
        }
    });
    group.add(&combo);
    let row = adw::ActionRow::builder()
        .title("Modelos e bastidores")
        .subtitle("Configurar ppm, trocas de linha e áreas personalizadas")
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let u = ui.clone();
    row.connect_activated(move |row| choose_model(&u, row));
    group.add(&row);
    group
}

fn choose_model(ui: &Ui, parent: &adw::ActionRow) {
    let dialog = adw::AlertDialog::new(
        Some("Configurar modelo"),
        Some("Selecione um modelo para editar suas opções de planejamento."),
    );
    let names = Profile::MODELS.map(Profile::name);
    let picker = gtk::DropDown::from_strings(&names);
    let plan = ui
        .state
        .borrow()
        .preferences
        .planning
        .resolve(ui.machines.selected().as_ref(), &ui.machines.registered());
    picker.set_selected(
        Profile::MODELS
            .iter()
            .position(|m| *m == plan.profile.model())
            .unwrap_or(1) as u32,
    );
    dialog.set_extra_child(Some(&picker));
    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("edit", "Configurar");
    dialog.set_response_appearance("edit", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    let u = ui.clone();
    let weak = parent.downgrade();
    dialog.connect_response(Some("edit"), move |_, _| {
        if let (Some(model), Some(parent)) = (
            Profile::MODELS.get(picker.selected() as usize),
            weak.upgrade(),
        ) {
            edit_model(&u, &parent, *model);
        }
    });
    // Present relative to the preferences page, not the obscured main window.
    dialog.present(Some(parent));
}

fn edit_model(ui: &Ui, parent: &adw::ActionRow, model: Profile) {
    let settings = ui.state.borrow().preferences.planning.model(model);
    let area = model.area().unwrap();
    let max = model.maximum_ppm().unwrap();
    let dialog = adw::AlertDialog::new(
        Some(model.name()),
        Some(
            "Dimensões são áreas úteis de bordado. Bastidores personalizados são referências geométricas, não acessórios homologados.",
        ),
    );
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let speed = gtk::SpinButton::with_range(1., f64::from(max), 25.);
    speed.set_value(f64::from(settings.timing.ppm));
    let change = gtk::SpinButton::with_range(0., 3600., 5.);
    change.set_value(f64::from(settings.timing.change_seconds));
    body.append(&label(
        &format!("Velocidade média (máximo nominal: {max} ppm)"),
        "dim-label",
    ));
    body.append(&speed);
    body.append(&label("Segundos por troca de linha", "dim-label"));
    body.append(&change);
    let official = label(
        &format!(
            "Bastidores oficiais: {}",
            model
                .hoops()
                .iter()
                .copied()
                .map(Hoop::name)
                .collect::<Vec<_>>()
                .join(" · ")
        ),
        "caption",
    );
    official.set_wrap(true);
    body.append(&official);
    body.append(&label("Bastidores personalizados", "heading"));
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    let custom = Rc::new(RefCell::new(settings.custom));
    rebuild(&list, &custom);
    body.append(&list);
    let input = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let width = gtk::SpinButton::with_range(0.1, f64::from(area.width) / 10., 1.);
    let height = gtk::SpinButton::with_range(0.1, f64::from(area.height) / 10., 1.);
    for w in [&width, &height] {
        w.set_digits(1);
        w.set_value(100.);
        w.set_hexpand(true);
    }
    width.set_tooltip_text(Some("Largura em mm"));
    height.set_tooltip_text(Some("Altura em mm"));
    input.append(&width);
    input.append(&label("×", ""));
    input.append(&height);
    let add = super::icon("list-add-symbolic", "Adicionar bastidor personalizado");
    input.append(&add);
    body.append(&input);
    let notice = label("", "caption");
    notice.set_wrap(true);
    body.append(&notice);
    let (list_ref, custom_ref) = (list.downgrade(), custom.clone());
    add.connect_clicked(move |_| {
        let h = Hoop {
            width: (width.value() * 10.).round() as u32,
            height: (height.value() * 10.).round() as u32,
        };
        if !valid_custom(model, h)
            || model.hoops().contains(&h)
            || custom_ref.borrow().contains(&h)
            || custom_ref.borrow().len() >= 24
        {
            notice.set_text("Dimensão inválida, duplicada ou limite de 24 personalizados.");
            return;
        }
        custom_ref.borrow_mut().push(h);
        notice.set_text("");
        if let Some(list) = list_ref.upgrade() {
            rebuild(&list, &custom_ref);
        }
    });
    let scroll = super::scroll(&body);
    scroll.set_max_content_height(440);
    scroll.set_propagate_natural_height(true);
    dialog.set_extra_child(Some(&scroll));
    dialog.add_response("cancel", "Cancelar");
    dialog.add_response("save", "Salvar");
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_close_response("cancel");
    let u = ui.clone();
    dialog.connect_response(Some("save"), move |_, _| {
        save(&u, |s| {
            s.models.insert(
                model,
                crate::planning::ModelSettings {
                    timing: crate::timing::Timing {
                        ppm: speed.value_as_int() as u32,
                        change_seconds: change.value_as_int() as u32,
                    },
                    custom: custom.borrow().clone(),
                },
            );
        });
    });
    dialog.present(Some(parent));
}
fn rebuild(list: &gtk::ListBox, custom: &Rc<RefCell<Vec<Hoop>>>) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    for h in custom.borrow().iter().copied() {
        let row = adw::ActionRow::builder().title(h.name()).build();
        let remove = super::icon("user-trash-symbolic", "Remover bastidor personalizado");
        remove.add_css_class("flat");
        let (weak, custom) = (list.downgrade(), custom.clone());
        remove.connect_clicked(move |_| {
            custom.borrow_mut().retain(|x| *x != h);
            if let Some(list) = weak.upgrade() {
                rebuild(&list, &custom);
            }
        });
        row.add_suffix(&remove);
        list.append(&row);
    }
}
