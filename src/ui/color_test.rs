use super::{Outcome, clear, icon, label, name, result, viewport, work};
use crate::{
    palette_edit::PaletteEdit,
    stitch_steps::{ColorBlock, ColorOverrides, color_blocks, draw_sequence, effective_color, rgb},
};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone)]
pub(super) enum Source {
    File(PathBuf),
    Queue { id: i64, title: String },
}

impl Source {
    fn title(&self) -> String {
        match self {
            Self::File(path) => name(path),
            Self::Queue { title, .. } => title.clone(),
        }
    }

    fn read(&self) -> Outcome<PaletteEdit> {
        match self {
            Self::File(path) => result(PaletteEdit::open(path)),
            Self::Queue { id, .. } => result(crate::queue::read_palette(*id)),
        }
    }
}

pub(super) fn open(
    parent: &gtk::Window,
    source: Source,
    on_saved: impl Fn(PathBuf, bool) + 'static,
) {
    let title = source.title();
    let window = adw::Window::builder()
        .title("Testar cores")
        .transient_for(parent)
        .modal(true)
        .default_width(900)
        .default_height(680)
        .build();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new("Testar cores", &title)));
    let copy = gtk::Button::with_label("Exportar como cópia…");
    copy.add_css_class("suggested-action");
    let replace = gtk::Button::with_label("Substituir…");
    copy.set_sensitive(false);
    replace.set_sensitive(false);
    header.pack_end(&copy);
    header.pack_end(&replace);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.set_vexpand(true);
    let loading = gtk::Spinner::new();
    loading.set_halign(gtk::Align::Center);
    loading.set_valign(gtk::Align::Center);
    loading.set_vexpand(true);
    loading.start();
    body.append(&loading);
    let stage = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stage.append(&header);
    stage.append(&body);
    window.set_content(Some(&stage));
    window.present();

    let weak = window.downgrade();
    work(
        move || source.read(),
        move |out| {
            let Some(window) = weak.upgrade() else { return };
            clear(&body);
            match out {
                Ok(document) => {
                    let editor = Rc::new(Editor {
                        window: window.downgrade(),
                        status: Default::default(),
                        copy: copy.downgrade(),
                        replace: replace.downgrade(),
                        busy: Cell::new(false),
                        colors: Rc::new(RefCell::new(ColorOverrides::new())),
                        document: Arc::new(document),
                        on_saved: Box::new(on_saved),
                    });
                    build(&body, &editor, &title);
                }
                Err(e) => body.append(
                    &adw::StatusPage::builder()
                        .icon_name("dialog-error-symbolic")
                        .title("Matriz indisponível")
                        .description(e)
                        .vexpand(true)
                        .build(),
                ),
            }
        },
    );
}

struct Editor {
    window: glib::WeakRef<adw::Window>,
    status: glib::WeakRef<gtk::Label>,
    copy: glib::WeakRef<gtk::Button>,
    replace: glib::WeakRef<gtk::Button>,
    busy: Cell<bool>,
    colors: Rc<RefCell<ColorOverrides>>,
    document: Arc<PaletteEdit>,
    on_saved: Box<dyn Fn(PathBuf, bool)>,
}

impl Editor {
    fn update_actions(&self) {
        if let Some(button) = self.copy.upgrade() {
            button.set_sensitive(!self.busy.get());
        }
        if let Some(button) = self.replace.upgrade() {
            button.set_sensitive(
                !self.busy.get()
                    && self.document.replacement_path().is_some()
                    && !self.colors.borrow().is_empty(),
            );
        }
    }

    fn save(self: &Rc<Self>, path: PathBuf, replace: bool) {
        if self.busy.replace(true) {
            return;
        }
        self.update_actions();
        if let Some(status) = self.status.upgrade() {
            status.set_text("Salvando matriz…");
        }
        let colors = self.colors.borrow().clone();
        let document = self.document.clone();
        let editor = self.clone();
        work(
            move || {
                if replace {
                    result(document.replace(&colors))?;
                } else {
                    result(document.copy(&path, &colors))?;
                }
                Ok(path)
            },
            move |out| {
                editor.busy.set(false);
                editor.update_actions();
                match out {
                    Ok(path) => {
                        if !replace && let Some(status) = editor.status.upgrade() {
                            status.set_text(&format!("Cópia salva em {}", path.display()));
                        }
                        (editor.on_saved)(path, replace);
                        if replace && let Some(window) = editor.window.upgrade() {
                            window.destroy();
                        }
                    }
                    Err(e) => {
                        if let Some(status) = editor.status.upgrade() {
                            status.set_text(&e);
                        }
                        if let Some(window) = editor.window.upgrade() {
                            let dialog = adw::AlertDialog::new(
                                Some("Não foi possível salvar a matriz"),
                                Some(&e),
                            );
                            dialog.add_response("close", "Fechar");
                            dialog.present(Some(&window));
                        }
                    }
                }
            },
        );
    }
}

fn build(body: &gtk::Box, editor: &Rc<Editor>, title: &str) {
    let blocks = Rc::new(color_blocks(&editor.document.design.sequence));
    if blocks.is_empty() {
        body.append(&label(
            "A matriz não contém uma sequência de cores.",
            "dim-label",
        ));
        return;
    }
    let status = label("", "dim-label");
    status.set_wrap(true);
    status.set_margin_start(12);
    status.set_margin_end(12);
    status.set_margin_top(6);
    status.set_margin_bottom(10);
    editor.status.set(Some(&status));

    let selection = list_blocks(&blocks);
    let highlight = gtk::CheckButton::with_label("Destacar cor selecionada");
    highlight.set_active(true);
    let (preview, drawing) = preview(editor, blocks.clone(), selection.clone(), highlight.clone());
    let weak_drawing = drawing.downgrade();
    highlight.connect_toggled(move |_| {
        if let Some(drawing) = weak_drawing.upgrade() {
            drawing.queue_draw();
        }
    });
    let split = gtk::Paned::new(gtk::Orientation::Horizontal);
    split.set_position(285);
    split.set_resize_start_child(false);
    split.set_shrink_start_child(false);
    split.set_wide_handle(false);
    split.set_vexpand(true);
    split.set_start_child(Some(&sidebar(
        editor, blocks, selection, &drawing, &highlight,
    )));
    split.set_end_child(Some(&preview));
    body.append(&split);
    body.append(&status);

    if let Some(window) = editor.window.upgrade() {
        let weak = Rc::downgrade(editor);
        window.connect_close_request(move |_| {
            if weak.upgrade().is_some_and(|editor| editor.busy.get()) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }
    if let Some(copy) = editor.copy.upgrade() {
        let editor = editor.clone();
        let stem = Path::new(title)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("matriz");
        let filename = format!("{stem}-cores.pes");
        copy.connect_clicked(move |_| choose_copy(&editor, &filename));
    }
    if let Some(replace) = editor.replace.upgrade() {
        if editor.document.replacement_path().is_none() {
            status.set_text("Exportação em PES. A substituição está disponível para arquivos PES com tabela RGB completa.");
        }
        let editor = editor.clone();
        replace.connect_clicked(move |_| confirm_replacement(&editor));
    }
    editor.update_actions();
}

fn list_blocks(blocks: &[ColorBlock]) -> gtk::SingleSelection {
    let names = blocks
        .iter()
        .map(|b| format!("#{:06X}", b.color))
        .collect::<Vec<_>>();
    let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
    gtk::SingleSelection::new(Some(gtk::StringList::new(&refs)))
}

fn sidebar(
    editor: &Rc<Editor>,
    blocks: Rc<Vec<ColorBlock>>,
    selection: gtk::SingleSelection,
    drawing: &gtk::DrawingArea,
    highlight: &gtk::CheckButton,
) -> gtk::Box {
    let factory = gtk::SignalListItemFactory::new();
    let document = editor.document.clone();
    let rows = blocks.clone();
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(b) = rows.get(item.position() as usize) else {
            return;
        };
        let Some(value) = item.item().and_downcast::<gtk::StringObject>() else {
            return;
        };
        let displayed = value.string();
        let color = parse_color(&displayed).unwrap_or(b.color);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.set_margin_top(6);
        row.set_margin_bottom(6);
        row.set_margin_start(8);
        row.set_margin_end(8);
        let swatch = gtk::DrawingArea::new();
        swatch.set_content_width(22);
        swatch.set_content_height(22);
        swatch.set_valign(gtk::Align::Center);
        swatch.set_draw_func(move |_, cr, w, h| {
            rgb(cr, color);
            cr.rectangle(1., 1., f64::from(w - 2), f64::from(h - 2));
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.4, 0.4, 0.4, 0.65);
            cr.set_line_width(1.);
            let _ = cr.stroke();
        });
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.append(&label(&format!("Bloco {} · {displayed}", b.index + 1), ""));
        let detail = label(&format!("{} pontos", b.stitches), "dim-label");
        text.append(&detail);
        if let Some(thread) = document
            .thread_labels
            .get(b.index)
            .filter(|s| !s.is_empty())
        {
            let thread_label = label(thread, "caption");
            thread_label.add_css_class("dim-label");
            thread_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            thread_label.set_tooltip_text(Some(thread));
            text.append(&thread_label);
        }
        row.append(&swatch);
        row.append(&text);
        item.set_child(Some(&row));
    });
    factory.connect_unbind(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(gtk::Widget::NONE);
        }
    });
    let list = gtk::ListView::new(Some(selection.clone()), Some(factory));
    list.add_css_class("boxed-list");
    list.update_property(&[gtk::accessible::Property::Label("Blocos da sequência")]);

    let hex = gtk::Entry::builder()
        .placeholder_text("#RRGGBB")
        .max_length(7)
        .hexpand(true)
        .build();
    hex.update_property(&[gtk::accessible::Property::Label("Cor hexadecimal do bloco")]);
    let choose = icon("color-select-symbolic", "Escolher cor");
    let revert = gtk::Button::with_label("Reverter bloco");
    let reset = gtk::Button::with_label("Restaurar todas");
    revert.add_css_class("flat");
    reset.add_css_class("flat");
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    controls.add_css_class("linked");
    controls.append(&hex);
    controls.append(&choose);
    let resets = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    resets.append(&revert);
    resets.append(&reset);

    let panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    panel.set_margin_top(12);
    panel.set_margin_bottom(4);
    panel.set_margin_start(12);
    panel.set_margin_end(12);
    panel.append(&label("Blocos da sequência", "heading"));
    panel.append(&super::scroll(&list));
    panel.append(&controls);
    panel.append(&resets);
    panel.append(highlight);

    let syncing = Rc::new(Cell::new(false));
    let refresh = {
        let selection = selection.downgrade();
        let widgets = (hex.downgrade(), revert.downgrade(), reset.downgrade());
        let blocks = blocks.clone();
        let colors = editor.colors.clone();
        let syncing = syncing.clone();
        Rc::new(move |sync_text: bool| {
            let (Some(selection), Some(hex), Some(revert), Some(reset)) = (
                selection.upgrade(),
                widgets.0.upgrade(),
                widgets.1.upgrade(),
                widgets.2.upgrade(),
            ) else {
                return;
            };
            let Some(b) = blocks.get(selection.selected() as usize) else {
                return;
            };
            let current = effective_color(&colors.borrow(), b.index, b.color);
            if sync_text {
                syncing.set(true);
                hex.set_text(&format!("#{current:06X}"));
                syncing.set(false);
            }
            revert.set_sensitive(current != b.color);
            reset.set_sensitive(!colors.borrow().is_empty());
        })
    };
    let modify = {
        let selection = selection.downgrade();
        let drawing = drawing.downgrade();
        let editor = editor.clone();
        let blocks = blocks.clone();
        let refresh = refresh.clone();
        let syncing = syncing.clone();
        Rc::new(move |row: usize, color: Option<u32>, sync_text: bool| {
            let Some(selection) = selection.upgrade() else {
                return;
            };
            let Some(model) = selection.model().and_downcast::<gtk::StringList>() else {
                return;
            };
            let Some(b) = blocks.get(row) else { return };
            let mut colors = editor.colors.borrow_mut();
            let changed = if let Some(color) = color {
                if effective_color(&colors, b.index, b.color) == color {
                    return;
                }
                if color == b.color {
                    colors.remove(&b.index);
                } else {
                    colors.insert(b.index, color);
                }
                vec![row]
            } else {
                let changed = blocks
                    .iter()
                    .enumerate()
                    .filter_map(|(i, b)| colors.contains_key(&b.index).then_some(i))
                    .collect();
                colors.clear();
                changed
            };
            drop(colors);

            let selected = selection.selected();
            syncing.set(true);
            for row in changed {
                let b = &blocks[row];
                let color = effective_color(&editor.colors.borrow(), b.index, b.color);
                model.splice(row as u32, 1, &[&format!("#{color:06X}")]);
            }
            selection.set_selected(selected);
            syncing.set(false);
            refresh(sync_text);
            editor.update_actions();
            if let Some(drawing) = drawing.upgrade() {
                drawing.queue_draw();
            }
        })
    };
    {
        let refresh = refresh.clone();
        let syncing = syncing.clone();
        let drawing = drawing.downgrade();
        selection.connect_selected_notify(move |_| {
            if !syncing.get() {
                refresh(true);
                if let Some(drawing) = drawing.upgrade() {
                    drawing.queue_draw();
                }
            }
        });
    }
    {
        let selection = selection.downgrade();
        let modify = modify.clone();
        let syncing = syncing.clone();
        hex.connect_changed(move |hex| {
            if !syncing.get()
                && let (Some(selection), Some(color)) =
                    (selection.upgrade(), parse_color(&hex.text()))
            {
                modify(selection.selected() as usize, Some(color), false);
            }
        });
    }
    {
        let selection = selection.downgrade();
        let modify = modify.clone();
        let colors = editor.colors.clone();
        let blocks = blocks.clone();
        choose.connect_clicked(move |button| {
            let Some(selection) = selection.upgrade() else {
                return;
            };
            let index = selection.selected() as usize;
            let Some(b) = blocks.get(index) else { return };
            let color = effective_color(&colors.borrow(), b.index, b.color);
            let [_, r, g, b] = color.to_be_bytes();
            let initial = gdk::RGBA::new(
                f32::from(r) / 255.,
                f32::from(g) / 255.,
                f32::from(b) / 255.,
                1.,
            );
            let window = button.root().and_downcast::<gtk::Window>();
            let picker = gtk::ColorDialog::builder()
                .title("Cor do bloco")
                .with_alpha(false)
                .build();
            let modify = modify.clone();
            picker.choose_rgba(
                window.as_ref(),
                Some(&initial),
                gio::Cancellable::NONE,
                move |out| {
                    if let Ok(rgba) = out {
                        let byte = |c: f32| (c * 255.).round() as u8;
                        let color = u32::from_be_bytes([
                            0,
                            byte(rgba.red()),
                            byte(rgba.green()),
                            byte(rgba.blue()),
                        ]);
                        modify(index, Some(color), true);
                    }
                },
            );
        });
    }
    {
        let selection = selection.downgrade();
        let modify = modify.clone();
        revert.connect_clicked(move |_| {
            if let Some(selection) = selection.upgrade() {
                let row = selection.selected() as usize;
                if let Some(b) = blocks.get(row) {
                    modify(row, Some(b.color), true);
                }
            }
        });
    }
    reset.connect_clicked(move |_| modify(0, None, true));
    refresh(true);
    panel
}

fn parse_color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    (digits.len() == 6 && digits.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

fn preview(
    editor: &Editor,
    blocks: Rc<Vec<ColorBlock>>,
    selection: gtk::SingleSelection,
    highlight: gtk::CheckButton,
) -> (gtk::Box, gtk::DrawingArea) {
    let (viewport, pane) = viewport::Viewport::new(false, true);
    pane.set_margin_top(12);
    pane.set_margin_start(10);
    pane.set_margin_end(12);
    pane.set_margin_bottom(4);
    pane.set_hexpand(true);
    let camera = viewport.state();
    let area = viewport.area().clone();
    let document = editor.document.clone();
    let colors = editor.colors.clone();
    let (l, t, r, b) = document.design.bounds();
    let (dw, dh) = (
        f64::from(r.abs_diff(l).max(1)),
        f64::from(b.abs_diff(t).max(1)),
    );
    area.set_draw_func(move |_, cr, width, height| {
        let (w, h) = (f64::from(width), f64::from(height));
        let cam = camera.get();
        viewport::clip_canvas(cr, width, height);
        cr.set_source_rgb(0.953, 0.941, 0.910);
        let _ = cr.paint();
        let scale = ((w - 28.).max(1.) / dw).min((h - 28.).max(1.) / dh) * cam.zoom;
        let (ox, oy) = (
            (w - dw * scale) / 2. + w * cam.x,
            (h - dh * scale) / 2. + h * cam.y,
        );
        let colors = colors.borrow();
        let sequence = &document.design.sequence;
        let project = |x, y| {
            (
                ox + (f64::from(x) - f64::from(l)) * scale,
                oy + (f64::from(y) - f64::from(t)) * scale,
            )
        };
        if highlight.is_active()
            && let Some(block) = blocks.get(selection.selected() as usize)
        {
            let selected_color = effective_color(&colors, block.index, block.color);
            let draw_silhouette = |width, color| {
                for block in blocks.iter().filter(|block| {
                    effective_color(&colors, block.index, block.color) == selected_color
                }) {
                    draw_sequence(
                        cr,
                        sequence,
                        block.start..block.end,
                        project,
                        |_| color,
                        false,
                        width,
                    );
                }
            };

            // Keep a bright rim where the silhouette meets the softer outer glow.
            let silhouette_width = 8.;
            cr.push_group();
            for (extra_width, color, opacity) in [
                (8., 0x367AF5, 0.08),
                (6., 0x367AF5, 0.14),
                (4., 0x367AF5, 0.24),
                (2., 0x1688FF, 0.90),
            ] {
                cr.push_group();
                draw_silhouette(silhouette_width + extra_width, color);
                if cr.pop_group_to_source().is_ok() {
                    let _ = cr.paint_with_alpha(opacity);
                }
            }
            cr.set_operator(cairo::Operator::DestOut);
            draw_silhouette(silhouette_width, 0);
            if cr.pop_group_to_source().is_ok() {
                let _ = cr.paint();
            }
        }
        draw_sequence(
            cr,
            sequence,
            0..sequence.len(),
            project,
            |step| effective_color(&colors, step.block, step.color),
            false,
            1.3,
        );
    });
    (pane, area)
}

fn choose_copy(editor: &Rc<Editor>, filename: &str) {
    let Some(window) = editor.window.upgrade() else {
        return;
    };
    let picker = gtk::FileDialog::builder()
        .title("Exportar cópia PES")
        .initial_name(filename)
        .build();
    let editor = editor.clone();
    picker.save(
        Some(&window),
        gio::Cancellable::NONE,
        move |out| match out {
            Ok(file) => match file.path() {
                Some(path) => editor.save(path, false),
                None => {
                    if let Some(status) = editor.status.upgrade() {
                        status.set_text("Escolha um arquivo de destino local.");
                    }
                }
            },
            Err(e)
                if !e.matches(gtk::DialogError::Dismissed)
                    && !e.matches(gtk::DialogError::Cancelled) =>
            {
                if let Some(status) = editor.status.upgrade() {
                    status.set_text(&e.to_string());
                }
            }
            Err(_) => {}
        },
    );
}

fn confirm_replacement(editor: &Rc<Editor>) {
    let (Some(window), Some(path)) = (editor.window.upgrade(), editor.document.replacement_path())
    else {
        return;
    };
    let path = path.to_path_buf();
    let first = adw::AlertDialog::new(
        Some("Revisar substituição"),
        Some(&format!(
            "As alterações em {} bloco(s) serão gravadas neste arquivo PES:\n\n{}",
            editor.colors.borrow().len(),
            path.display()
        )),
    );
    first.add_response("cancel", "Cancelar");
    first.add_response("continue", "Continuar");
    first.set_close_response("cancel");
    first.set_default_response(Some("cancel"));
    let editor = editor.clone();
    let parent = window.downgrade();
    first.connect_response(Some("continue"), move |_, _| {
        let Some(window) = parent.upgrade() else {
            return;
        };
        let second = adw::AlertDialog::new(
            Some("Substituir arquivo original?"),
            Some(&format!(
                "As cores existentes em {} serão sobrescritas.",
                path.display()
            )),
        );
        second.add_response("cancel", "Cancelar");
        second.add_response("replace", "Substituir original");
        second.set_response_appearance("replace", adw::ResponseAppearance::Destructive);
        second.set_close_response("cancel");
        second.set_default_response(Some("cancel"));
        let (editor, path) = (editor.clone(), path.clone());
        second.connect_response(Some("replace"), move |_, _| editor.save(path.clone(), true));
        second.present(Some(&window));
    });
    first.present(Some(&window));
}
