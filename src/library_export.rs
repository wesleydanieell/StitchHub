use crate::{library::Entry, pec::Design, stitch_steps::rgb};
use cairo::{Context, Format, ImageSurface, PdfSurface};
use gtk::{gio, prelude::*};
use std::{
    f64::consts::PI,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const WIDTH: i32 = 595;
const HEIGHT: i32 = 842;
const RESOLUTION: i32 = 2;
const PAGE_MARGIN: f64 = 32.;
const CONTENT_TOP: f64 = 78.;
const CONTENT_BOTTOM: f64 = 806.;
const GRID_GAP: f64 = 12.;
const LIST_ROW_HEIGHT: f64 = 70.;
const LIST_GAP: f64 = 6.;

pub(crate) fn page_size() -> (f64, f64) {
    (f64::from(WIDTH), f64::from(HEIGHT))
}

#[derive(Clone, Copy)]
pub(crate) enum OutputFormat {
    Pdf,
    Png,
    Jpg,
}

impl OutputFormat {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Png => "png",
            Self::Jpg => "jpg",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    Grid { columns: usize },
    List,
    Single,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Summary {
    pub title: String,
    pub detail: String,
    pub included: bool,
    pub value: Option<String>,
}

struct Item {
    path: PathBuf,
    width: u16,
    height: u16,
    stitches: usize,
    colors: usize,
    has_preview: bool,
    design: OnceLock<Option<Design>>,
}

impl Item {
    fn from_entry(entry: Entry) -> Self {
        Self {
            path: entry.path,
            width: entry.width,
            height: entry.height,
            stitches: entry.stitches,
            colors: entry.colors,
            has_preview: entry.has_preview && entry.error.is_none(),
            design: OnceLock::new(),
        }
    }

    fn title(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    fn extension(&self) -> String {
        self.path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_uppercase()
    }

    fn load_design(&self) -> Option<&Design> {
        self.design
            .get_or_init(|| {
                self.has_preview
                    .then(|| Design::read(&self.path).ok())
                    .flatten()
            })
            .as_ref()
    }
}

pub(crate) struct Document {
    title: Mutex<String>,
    items: Vec<Item>,
    included: Mutex<Vec<bool>>,
    price_per_thousand: Mutex<Option<f64>>,
}

impl Document {
    pub(crate) fn new(title: impl Into<String>, entries: Vec<Entry>) -> Result<Self> {
        let title = title.into().trim().to_owned();
        let items = entries
            .into_iter()
            .filter(|entry| entry.error.is_none())
            .map(Item::from_entry)
            .collect::<Vec<_>>();
        if items.is_empty() {
            return Err("A biblioteca não contém matrizes para exportar.".into());
        }
        let included = vec![true; items.len()];
        Ok(Self {
            title: Mutex::new(if title.is_empty() {
                "Catálogo de matrizes".into()
            } else {
                title
            }),
            items,
            included: Mutex::new(included),
            price_per_thousand: Mutex::new(None),
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn included_count(&self) -> usize {
        self.included_indices().len()
    }

    fn included_flags(&self) -> Vec<bool> {
        self.included
            .lock()
            .map(|flags| flags.clone())
            .unwrap_or_else(|_| vec![true; self.items.len()])
    }

    #[cfg(test)]
    pub(crate) fn summaries(&self) -> Vec<Summary> {
        let included = self.included_flags();
        self.items
            .iter()
            .zip(included)
            .map(|(item, included)| Summary {
                title: item.title(),
                detail: summary_detail(item),
                included,
                value: self.item_value_label(item),
            })
            .collect()
    }

    pub(crate) fn summary(&self, index: usize) -> Option<Summary> {
        let item = self.items.get(index)?;
        Some(Summary {
            title: item.title(),
            detail: summary_detail(item),
            included: self.is_included(index),
            value: self.item_value_label(item),
        })
    }

    pub(crate) fn set_price_per_thousand(&self, price: Option<f64>) {
        if let Ok(mut current) = self.price_per_thousand.lock() {
            *current = price.filter(|value| value.is_finite() && *value >= 0.);
        }
    }

    pub(crate) fn price_per_thousand(&self) -> Option<f64> {
        *self.price_per_thousand.lock().ok()?
    }

    fn item_value(&self, item: &Item) -> Option<f64> {
        let price = self.price_per_thousand()?;
        Some(item.stitches as f64 / 1000.0 * price)
    }

    fn item_value_label(&self, item: &Item) -> Option<String> {
        self.item_value(item).map(format_brl)
    }

    pub(crate) fn page_of(&self, layout: Layout, index: usize) -> Option<usize> {
        if index >= self.items.len() {
            return None;
        }
        Some(match layout {
            Layout::Single => index,
            Layout::List => index / list_metrics().rows,
            Layout::Grid { columns } => index / grid_metrics(columns).per_page,
        })
    }

    pub(crate) fn set_included(&self, index: usize, included: bool) {
        if let Ok(mut flags) = self.included.lock()
            && let Some(flag) = flags.get_mut(index)
        {
            *flag = included;
        }
    }

    pub(crate) fn set_all_included(&self, included: bool) {
        if let Ok(mut flags) = self.included.lock() {
            flags.fill(included);
        }
    }

    pub(crate) fn is_included(&self, index: usize) -> bool {
        self.included
            .lock()
            .ok()
            .and_then(|flags| flags.get(index).copied())
            .unwrap_or(false)
    }

    pub(crate) fn title(&self) -> String {
        self.title
            .lock()
            .map(|title| title.clone())
            .unwrap_or_else(|_| "Catálogo de matrizes".into())
    }

    pub(crate) fn set_title(&self, title: &str) {
        let title = title.trim();
        if let Ok(mut current) = self.title.lock() {
            *current = if title.is_empty() {
                "Catálogo de matrizes".into()
            } else {
                title.to_owned()
            };
        }
    }

    fn included_indices(&self) -> Vec<usize> {
        match self.included.lock() {
            Ok(flags) => flags
                .iter()
                .enumerate()
                .filter_map(|(index, &included)| included.then_some(index))
                .collect(),
            Err(_) => (0..self.items.len()).collect(),
        }
    }

    pub(crate) fn page_count(&self, layout: Layout) -> usize {
        page_count_for(self.included_count(), layout)
    }

    pub(crate) fn preview_page_count(&self, layout: Layout) -> usize {
        page_count_for(self.items.len(), layout)
    }

    #[cfg(test)]
    pub(crate) fn preview(&self, layout: Layout, page: usize) -> Result<Vec<u8>> {
        self.preview_state(layout, page, &[], None)
    }

    #[cfg(test)]
    pub(crate) fn preview_focused(
        &self,
        layout: Layout,
        page: usize,
        focus: Option<usize>,
    ) -> Result<Vec<u8>> {
        let selected = focus.into_iter().collect::<Vec<_>>();
        self.preview_state(layout, page, &selected, focus)
    }

    pub(crate) fn preview_state(
        &self,
        layout: Layout,
        page: usize,
        selected: &[usize],
        anchor: Option<usize>,
    ) -> Result<Vec<u8>> {
        if page >= self.preview_page_count(layout) {
            return Err("Página do catálogo fora do intervalo.".into());
        }
        let entries = self
            .included_flags()
            .into_iter()
            .enumerate()
            .collect::<Vec<_>>();
        let surface = self.raster(1.25, |cr| {
            self.draw_page(
                cr,
                layout,
                page,
                &entries,
                FocusState { selected, anchor },
                &mut |_| true,
            )
        })?;
        let mut png = Vec::new();
        surface.write_to_png(&mut png)?;
        Ok(png)
    }

    pub(crate) fn hit_test(&self, layout: Layout, page: usize, x: f64, y: f64) -> Option<usize> {
        if page >= self.preview_page_count(layout) {
            return None;
        }
        let total = self.items.len();
        match layout {
            Layout::Single => Some(page),
            Layout::List => {
                if x < PAGE_MARGIN || x > f64::from(WIDTH) - PAGE_MARGIN {
                    return None;
                }
                let metrics = list_metrics();
                let start = page * metrics.rows;
                for row in 0..metrics.rows {
                    let index = start + row;
                    if index >= total {
                        break;
                    }
                    let top = CONTENT_TOP + row as f64 * (LIST_ROW_HEIGHT + LIST_GAP);
                    if y >= top && y <= top + LIST_ROW_HEIGHT {
                        return Some(index);
                    }
                }
                None
            }
            Layout::Grid { columns } => {
                let metrics = grid_metrics(columns);
                let start = page * metrics.per_page;
                for slot in 0..metrics.per_page {
                    let index = start + slot;
                    if index >= total {
                        break;
                    }
                    let column = slot % metrics.columns;
                    let row = slot / metrics.columns;
                    let left = PAGE_MARGIN + column as f64 * (metrics.card_width + GRID_GAP);
                    let top = CONTENT_TOP + row as f64 * (metrics.card_height + GRID_GAP);
                    if x >= left
                        && x <= left + metrics.card_width
                        && y >= top
                        && y <= top + metrics.card_height
                    {
                        return Some(index);
                    }
                }
                None
            }
        }
    }

    fn draw_page(
        &self,
        cr: &Context,
        layout: Layout,
        page: usize,
        entries: &[(usize, bool)],
        focus: FocusState<'_>,
        on_item: &mut impl FnMut(usize) -> bool,
    ) -> Result<()> {
        let pages = page_count_for(entries.len(), layout);
        let selected = entries.iter().filter(|(_, included)| *included).count();
        let title = self.title();
        self.draw_background(cr)?;
        self.draw_header(cr, &title, selected, entries.len(), pages)?;
        match layout {
            Layout::Grid { columns } => {
                self.draw_grid(cr, columns, page, entries, focus, on_item)?;
            }
            Layout::List => self.draw_list(cr, page, entries, focus, on_item)?,
            Layout::Single => {
                if !on_item(page) {
                    return Err("Exportação cancelada".into());
                }
                let (index, included) = entries[page];
                self.draw_single(
                    cr,
                    &self.items[index],
                    page,
                    entries.len(),
                    SingleStyle {
                        included,
                        selected: focus.selected.contains(&index),
                        anchor: focus.anchor == Some(index),
                    },
                )?;
            }
        }
        self.draw_footer(cr, page, pages)?;
        Ok(())
    }

    fn draw_background(&self, cr: &Context) -> Result<()> {
        cr.set_source_rgb(0.965, 0.969, 0.973);
        cr.paint()?;
        Ok(())
    }

    fn draw_header(
        &self,
        cr: &Context,
        title: &str,
        selected: usize,
        total: usize,
        pages: usize,
    ) -> Result<()> {
        cr.set_source_rgb(0.12, 0.14, 0.17);
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(20.);
        let title = fit_text(cr, &sanitize(title), f64::from(WIDTH) - 2. * PAGE_MARGIN);
        cr.move_to(PAGE_MARGIN, 37.);
        cr.show_text(&title)?;
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(10.);
        cr.set_source_rgb(0.37, 0.40, 0.44);
        let count = if selected == total {
            format!("{total} {}", if total == 1 { "matriz" } else { "matrizes" })
        } else {
            format!("{selected} de {total} selecionadas")
        };
        let subtitle = format!(
            "Catálogo de matrizes · {count} · {pages} {}",
            if pages == 1 { "página" } else { "páginas" }
        );
        cr.move_to(PAGE_MARGIN, 55.);
        cr.show_text(&subtitle)?;
        cr.set_source_rgb(0.82, 0.84, 0.87);
        cr.set_line_width(0.8);
        cr.move_to(PAGE_MARGIN, 66.);
        cr.line_to(f64::from(WIDTH) - PAGE_MARGIN, 66.);
        cr.stroke()?;
        Ok(())
    }

    fn draw_footer(&self, cr: &Context, page: usize, pages: usize) -> Result<()> {
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(8.5);
        cr.set_source_rgb(0.45, 0.48, 0.52);
        cr.move_to(PAGE_MARGIN, 824.);
        cr.show_text("StitchHub · Catálogo de matrizes")?;
        let page_label = format!("Página {} de {}", page + 1, pages);
        let width = cr.text_extents(&page_label)?.x_advance();
        cr.move_to(f64::from(WIDTH) - PAGE_MARGIN - width, 824.);
        cr.show_text(&page_label)?;
        Ok(())
    }

    fn draw_grid(
        &self,
        cr: &Context,
        columns: usize,
        page: usize,
        entries: &[(usize, bool)],
        focus: FocusState<'_>,
        on_item: &mut impl FnMut(usize) -> bool,
    ) -> Result<()> {
        let metrics = grid_metrics(columns);
        let start = page * metrics.per_page;
        let end = (start + metrics.per_page).min(entries.len());
        for (slot, position) in (start..end).enumerate() {
            if !on_item(position) {
                return Err("Exportação cancelada".into());
            }
            let (index, included) = entries[position];
            let item = &self.items[index];
            let column = slot % metrics.columns;
            let row = slot / metrics.columns;
            let x = PAGE_MARGIN + column as f64 * (metrics.card_width + GRID_GAP);
            let y = CONTENT_TOP + row as f64 * (metrics.card_height + GRID_GAP);
            self.draw_grid_card(
                cr,
                item,
                CardStyle {
                    included,
                    selected: focus.selected.contains(&index),
                    anchor: focus.anchor == Some(index),
                },
                x,
                y,
                &metrics,
            )?;
        }
        Ok(())
    }

    fn draw_grid_card(
        &self,
        cr: &Context,
        item: &Item,
        style: CardStyle,
        x: f64,
        y: f64,
        metrics: &GridMetrics,
    ) -> Result<()> {
        let CardStyle {
            included,
            selected,
            anchor,
        } = style;
        cr.set_source_rgb(1., 1., 1.);
        rounded_rectangle(cr, x, y, metrics.card_width, metrics.card_height, 8.);
        cr.fill_preserve()?;
        cr.set_source_rgb(0.86, 0.88, 0.90);
        cr.set_line_width(0.7);
        cr.stroke()?;

        let pad = 8.;
        let preview = (metrics.card_width - 2. * pad).max(8.);
        let preview_rect = (x + pad, y + pad, preview, preview);
        let design = included.then(|| item.load_design()).flatten();
        self.draw_art_loaded(cr, item, design, preview_rect)?;

        let text_x = x + pad + 1.;
        let text_width = (metrics.card_width - 2. * pad - 2.).max(10.);
        let title_y = y + pad + preview + 9. + metrics.title_size;
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(metrics.title_size);
        cr.set_source_rgb(0.12, 0.14, 0.17);
        let title = fit_text(cr, &sanitize(&item.title()), text_width);
        cr.move_to(text_x, title_y);
        cr.show_text(&title)?;

        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(metrics.detail_size);
        cr.set_source_rgb(0.37, 0.40, 0.44);
        let (first, second) = item_details(item);
        let first = fit_text(cr, &first, text_width);
        cr.move_to(text_x, title_y + metrics.detail_size * 1.35);
        cr.show_text(&first)?;
        let second = fit_text(cr, &second, text_width);
        cr.move_to(text_x, title_y + metrics.detail_size * 2.60);
        cr.show_text(&second)?;
        if let Some(value) = self.item_value_label(item) {
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(metrics.detail_size);
            cr.set_source_rgb(0.12, 0.14, 0.17);
            let value = fit_text(cr, &format!("Valor: {value}"), text_width);
            cr.move_to(text_x, title_y + metrics.detail_size * 3.85);
            cr.show_text(&value)?;
        }
        if !included {
            draw_excluded_overlay(
                cr,
                x,
                y,
                metrics.card_width,
                metrics.card_height,
                "Excluída",
            )?;
        }
        draw_selection_badge(cr, x + metrics.card_width - 13., y + 13., 7.5, included)?;
        if selected {
            draw_focus_ring(
                cr,
                x,
                y,
                metrics.card_width,
                metrics.card_height,
                8.,
                if anchor { 3.4 } else { 2.2 },
            )?;
        }
        Ok(())
    }

    fn draw_list(
        &self,
        cr: &Context,
        page: usize,
        entries: &[(usize, bool)],
        focus: FocusState<'_>,
        on_item: &mut impl FnMut(usize) -> bool,
    ) -> Result<()> {
        let metrics = list_metrics();
        let start = page * metrics.rows;
        let end = (start + metrics.rows).min(entries.len());
        let width = f64::from(WIDTH) - 2. * PAGE_MARGIN;
        for (row, position) in (start..end).enumerate() {
            if !on_item(position) {
                return Err("Exportação cancelada".into());
            }
            let (index, included) = entries[position];
            let item = &self.items[index];
            let y = CONTENT_TOP + row as f64 * (LIST_ROW_HEIGHT + LIST_GAP);
            cr.set_source_rgb(1., 1., 1.);
            rounded_rectangle(cr, PAGE_MARGIN, y, width, LIST_ROW_HEIGHT, 8.);
            cr.fill_preserve()?;
            cr.set_source_rgb(0.86, 0.88, 0.90);
            cr.set_line_width(0.7);
            cr.stroke()?;

            let thumb = 48.;
            let design = included.then(|| item.load_design()).flatten();
            self.draw_art_loaded(cr, item, design, (PAGE_MARGIN + 8., y + 8., thumb, thumb))?;

            let text_x = PAGE_MARGIN + 66.;
            let text_width = (width - 66. - 56.).max(10.);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(11.5);
            cr.set_source_rgb(0.12, 0.14, 0.17);
            let title = fit_text(cr, &sanitize(&item.title()), text_width);
            cr.move_to(text_x, y + 22.);
            cr.show_text(&title)?;

            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
            cr.set_font_size(9.);
            cr.set_source_rgb(0.37, 0.40, 0.44);
            let detail = fit_text(cr, &summary_detail(item), text_width);
            cr.move_to(text_x, y + 38.);
            cr.show_text(&detail)?;
            if let Some(value) = self.item_value_label(item) {
                cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
                cr.set_font_size(9.);
                cr.set_source_rgb(0.12, 0.14, 0.17);
                let value = fit_text(cr, &format!("Valor: {value}"), text_width);
                cr.move_to(text_x, y + 54.);
                cr.show_text(&value)?;
            }

            cr.set_font_size(8.5);
            cr.set_source_rgb(0.55, 0.58, 0.62);
            let number = format!("#{:03}", position + 1);
            let number_width = cr.text_extents(&number)?.x_advance();
            cr.move_to(f64::from(WIDTH) - PAGE_MARGIN - 12. - number_width, y + 39.);
            cr.show_text(&number)?;
            if !included {
                draw_excluded_overlay(cr, PAGE_MARGIN, y, width, LIST_ROW_HEIGHT, "Excluída")?;
            }
            draw_selection_badge(
                cr,
                f64::from(WIDTH) - PAGE_MARGIN - 48.,
                y + LIST_ROW_HEIGHT / 2.,
                7.5,
                included,
            )?;
            if focus.selected.contains(&index) {
                draw_focus_ring(
                    cr,
                    PAGE_MARGIN,
                    y,
                    width,
                    LIST_ROW_HEIGHT,
                    8.,
                    if focus.anchor == Some(index) {
                        3.4
                    } else {
                        2.2
                    },
                )?;
            }
        }
        Ok(())
    }

    fn draw_single(
        &self,
        cr: &Context,
        item: &Item,
        position: usize,
        total: usize,
        style: SingleStyle,
    ) -> Result<()> {
        let SingleStyle {
            included,
            selected,
            anchor,
        } = style;
        let width = f64::from(WIDTH) - 2. * PAGE_MARGIN;
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
        cr.set_font_size(17.);
        cr.set_source_rgb(0.12, 0.14, 0.17);
        let title = fit_text(cr, &sanitize(&item.title()), width);
        cr.move_to(PAGE_MARGIN, 104.);
        cr.show_text(&title)?;

        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(10.);
        cr.set_source_rgb(0.37, 0.40, 0.44);
        let details = if item.has_preview {
            format!(
                "{:.1} × {:.1} mm · {} pontos · {} cores · Matriz {} de {}",
                f64::from(item.width) / 10.,
                f64::from(item.height) / 10.,
                item.stitches,
                item.colors,
                position + 1,
                total
            )
        } else {
            format!(
                "Sem prévia · formato {} · Matriz {} de {}",
                item.extension(),
                position + 1,
                total
            )
        };
        cr.move_to(PAGE_MARGIN, 124.);
        cr.show_text(&details)?;
        if let Some(value) = self.item_value_label(item) {
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(11.);
            cr.set_source_rgb(0.12, 0.14, 0.17);
            cr.move_to(PAGE_MARGIN, 143.);
            cr.show_text(&format!("Valor: {value}"))?;
        }

        let design = included.then(|| item.load_design()).flatten();
        let art_rect = (PAGE_MARGIN, 160., width, 500.);
        self.draw_art_loaded(cr, item, design, art_rect)?;
        if !included {
            draw_excluded_overlay(
                cr,
                art_rect.0,
                art_rect.1,
                art_rect.2,
                art_rect.3,
                "Matriz excluída",
            )?;
        }
        draw_selection_badge(
            cr,
            art_rect.0 + art_rect.2 - 18.,
            art_rect.1 + 18.,
            10.,
            included,
        )?;
        if selected {
            draw_focus_ring(
                cr,
                art_rect.0,
                art_rect.1,
                art_rect.2,
                art_rect.3,
                5.,
                if anchor { 3.6 } else { 2.4 },
            )?;
        }

        if let Some(design) = design {
            let mut colors = design
                .paths
                .iter()
                .map(|(color, _)| *color)
                .collect::<Vec<_>>();
            colors.sort_unstable();
            colors.dedup();
            let swatch = 16.;
            let mut x = PAGE_MARGIN;
            let y = 682.;
            cr.set_font_size(9.);
            cr.set_source_rgb(0.37, 0.40, 0.44);
            cr.move_to(x, y - 7.);
            cr.show_text("Cores da matriz")?;
            for color in colors.into_iter().take(28) {
                rgb(cr, color);
                rounded_rectangle(cr, x, y, swatch, swatch, 3.);
                cr.fill_preserve()?;
                cr.set_source_rgb(0.78, 0.80, 0.83);
                cr.set_line_width(0.6);
                cr.stroke()?;
                x += swatch + 5.;
            }
        }
        Ok(())
    }

    fn draw_art_loaded(
        &self,
        cr: &Context,
        item: &Item,
        design: Option<&Design>,
        rect: (f64, f64, f64, f64),
    ) -> Result<()> {
        let (x, y, width, height) = rect;
        cr.save()?;
        rounded_rectangle(cr, x, y, width, height, 5.);
        cr.set_source_rgb(0.953, 0.941, 0.910);
        cr.fill_preserve()?;
        cr.clip();
        match design {
            Some(design) => draw_design(cr, design, x, y, width, height),
            None => draw_placeholder(cr, item, x, y, width, height)?,
        }
        cr.restore()?;
        Ok(())
    }

    fn raster(
        &self,
        resolution: f64,
        draw: impl FnOnce(&Context) -> Result<()>,
    ) -> Result<ImageSurface> {
        let width = (f64::from(WIDTH) * resolution).round() as i32;
        let height = (f64::from(HEIGHT) * resolution).round() as i32;
        let surface = ImageSurface::create(Format::Rgb24, width, height)?;
        let cr = Context::new(&surface)?;
        cr.scale(resolution, resolution);
        draw(&cr)?;
        Ok(surface)
    }
}

#[derive(Clone, Copy)]
struct FocusState<'a> {
    selected: &'a [usize],
    anchor: Option<usize>,
}

#[derive(Clone, Copy)]
struct CardStyle {
    included: bool,
    selected: bool,
    anchor: bool,
}

#[derive(Clone, Copy)]
struct SingleStyle {
    included: bool,
    selected: bool,
    anchor: bool,
}

struct GridMetrics {
    columns: usize,
    per_page: usize,
    card_width: f64,
    card_height: f64,
    title_size: f64,
    detail_size: f64,
}

fn grid_metrics(columns: usize) -> GridMetrics {
    let columns = columns.clamp(1, 6);
    let pad = 8.;
    let card_width =
        (f64::from(WIDTH) - 2. * PAGE_MARGIN - GRID_GAP * (columns as f64 - 1.)) / columns as f64;
    let preview = (card_width - 2. * pad).max(8.);
    let title_size = (card_width * 0.072).clamp(8.5, 11.5);
    let detail_size = (title_size * 0.82).clamp(7., 9.5);
    let text_height = title_size + 4.1 * detail_size + 4.;
    let card_height = pad + preview + 9. + text_height + pad;
    let available = CONTENT_BOTTOM - CONTENT_TOP;
    let rows = (((available + GRID_GAP) / (card_height + GRID_GAP)).floor() as usize).max(1);
    GridMetrics {
        columns,
        per_page: columns * rows,
        card_width,
        card_height,
        title_size,
        detail_size,
    }
}

struct ListMetrics {
    rows: usize,
}

fn list_metrics() -> ListMetrics {
    let available = CONTENT_BOTTOM - CONTENT_TOP;
    let rows = (((available + LIST_GAP) / (LIST_ROW_HEIGHT + LIST_GAP)).floor() as usize).max(1);
    ListMetrics { rows }
}

fn page_count_for(items: usize, layout: Layout) -> usize {
    if items == 0 {
        return 0;
    }
    match layout {
        Layout::Single => items,
        Layout::List => items.div_ceil(list_metrics().rows),
        Layout::Grid { columns } => items.div_ceil(grid_metrics(columns).per_page),
    }
}

fn format_brl(value: f64) -> String {
    let cents = (value * 100.).round().max(0.) as u64;
    let whole = (cents / 100).to_string();
    let mut grouped = String::new();
    for (index, digit) in whole.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    let grouped = grouped.chars().rev().collect::<String>();
    format!("R$ {grouped},{:02}", cents % 100)
}

fn item_details(item: &Item) -> (String, String) {
    if item.has_preview {
        (
            format!(
                "{:.1} × {:.1} mm",
                f64::from(item.width) / 10.,
                f64::from(item.height) / 10.
            ),
            format!("{} pontos · {} cores", item.stitches, item.colors),
        )
    } else {
        (
            format!("Formato {}", item.extension()),
            "Prévia não disponível".into(),
        )
    }
}

fn summary_detail(item: &Item) -> String {
    let (dimensions, metrics) = item_details(item);
    if item.has_preview {
        format!("{dimensions} · {metrics}")
    } else {
        format!("{metrics} · {dimensions}")
    }
}

fn draw_focus_ring(
    cr: &Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
    line_width: f64,
) -> Result<()> {
    cr.set_source_rgb(0.208, 0.518, 0.894);
    cr.set_line_width(line_width);
    rounded_rectangle(cr, x, y, width, height, radius);
    cr.stroke()?;
    Ok(())
}

fn draw_selection_badge(cr: &Context, cx: f64, cy: f64, radius: f64, included: bool) -> Result<()> {
    cr.new_sub_path();
    cr.arc(cx, cy, radius, 0., 2. * PI);
    cr.close_path();
    if included {
        cr.set_source_rgb(0.137, 0.506, 0.310);
        cr.fill()?;
        cr.set_source_rgb(1., 1., 1.);
        cr.set_line_width((radius * 0.32).max(1.));
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.move_to(cx - radius * 0.42, cy + radius * 0.02);
        cr.line_to(cx - radius * 0.12, cy + radius * 0.32);
        cr.line_to(cx + radius * 0.46, cy - radius * 0.30);
        cr.stroke()?;
    } else {
        cr.set_source_rgb(1., 1., 1.);
        cr.fill_preserve()?;
        cr.set_source_rgb(0.700, 0.227, 0.227);
        cr.set_line_width((radius * 0.28).max(1.));
        cr.stroke()?;
        cr.set_line_width((radius * 0.26).max(1.));
        cr.set_line_cap(cairo::LineCap::Round);
        let arm = radius * 0.38;
        cr.move_to(cx - arm, cy - arm);
        cr.line_to(cx + arm, cy + arm);
        cr.move_to(cx + arm, cy - arm);
        cr.line_to(cx - arm, cy + arm);
        cr.stroke()?;
    }
    Ok(())
}

fn draw_excluded_overlay(
    cr: &Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    text: &str,
) -> Result<()> {
    cr.set_source_rgba(0.965, 0.969, 0.973, 0.74);
    rounded_rectangle(cr, x, y, width, height, 8.);
    cr.fill()?;
    let font_size = (height * 0.085).clamp(7.5, 15.);
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size(font_size);
    let extents = cr.text_extents(text)?;
    let pill_width = extents.x_advance() + 12.;
    let pill_height = extents.height() + 8.;
    let pill_x = x + (width - pill_width) / 2.;
    let pill_y = y + (height - pill_height) / 2.;
    cr.set_source_rgb(1., 1., 1.);
    rounded_rectangle(
        cr,
        pill_x,
        pill_y,
        pill_width,
        pill_height,
        pill_height / 2.,
    );
    cr.fill_preserve()?;
    cr.set_source_rgba(0.55, 0.20, 0.20, 0.55);
    cr.set_line_width(0.7);
    cr.stroke()?;
    cr.set_source_rgb(0.55, 0.20, 0.20);
    cr.move_to(
        x + (width - extents.x_advance()) / 2.,
        y + (height + extents.height()) / 2.,
    );
    cr.show_text(text)?;
    Ok(())
}

fn rounded_rectangle(cr: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.).min(height / 2.).max(0.);
    cr.new_sub_path();
    cr.arc(x + width - radius, y + radius, radius, -PI / 2., 0.);
    cr.arc(x + width - radius, y + height - radius, radius, 0., PI / 2.);
    cr.arc(x + radius, y + height - radius, radius, PI / 2., PI);
    cr.arc(x + radius, y + radius, radius, PI, 3. * PI / 2.);
    cr.close_path();
}

fn draw_design(cr: &Context, design: &Design, x: f64, y: f64, width: f64, height: f64) {
    let (left, top, right, bottom) = design.bounds();
    let design_width = f64::from(right - left).max(1.);
    let design_height = f64::from(bottom - top).max(1.);
    let pad = 12f64.min(width.min(height) * 0.14);
    let scale = ((width - 2. * pad) / design_width)
        .min((height - 2. * pad) / design_height)
        .max(0.);
    let cx = (f64::from(left) + f64::from(right)) / 2.;
    let cy = (f64::from(top) + f64::from(bottom)) / 2.;
    let center_x = x + width / 2.;
    let center_y = y + height / 2.;
    let line_width = (0.9 * (width / 224.).max(height / 224.)).clamp(0.55, 2.2);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_line_width(line_width);
    for (color, path) in &design.paths {
        if path.len() < 2 {
            continue;
        }
        rgb(cr, *color);
        for (index, &(px, py)) in path.iter().enumerate() {
            let px = center_x + (f64::from(px) - cx) * scale;
            let py = center_y + (f64::from(py) - cy) * scale;
            if index == 0 {
                cr.move_to(px, py);
            } else {
                cr.line_to(px, py);
            }
        }
        let _ = cr.stroke();
    }
}

fn draw_placeholder(
    cr: &Context,
    item: &Item,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    let label = if item.extension().is_empty() {
        "MATRIZ".to_string()
    } else {
        item.extension()
    };
    cr.set_source_rgb(0.42, 0.45, 0.49);
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
    cr.set_font_size((height * 0.16).clamp(9., 30.));
    let extents = cr.text_extents(&label)?;
    cr.move_to(
        x + (width - extents.x_advance()) / 2.,
        y + (height + extents.height()) / 2.,
    );
    cr.show_text(&label)?;
    Ok(())
}

fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

fn fit_text(cr: &Context, text: &str, max_width: f64) -> String {
    if max_width <= 0. {
        return String::new();
    }
    if cr
        .text_extents(text)
        .is_ok_and(|extents| extents.x_advance() <= max_width)
    {
        return text.to_owned();
    }
    let mut fitted = text.to_owned();
    while !fitted.is_empty()
        && cr
            .text_extents(&format!("{fitted}…"))
            .is_ok_and(|extents| extents.x_advance() > max_width)
    {
        fitted.pop();
    }
    fitted.push('…');
    fitted
}

pub(crate) fn export(
    document: &Document,
    destination: &Path,
    name: &str,
    format: OutputFormat,
    layout: Layout,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err("Informe um nome válido, sem barras.".into());
    }
    let target = match format {
        OutputFormat::Pdf => destination.join(format!("{name}.pdf")),
        _ => destination.join(name),
    };
    if target.symlink_metadata().is_ok() {
        return Err("Já existe uma exportação com esse nome.".into());
    }
    let active = document
        .included_indices()
        .into_iter()
        .map(|index| (index, true))
        .collect::<Vec<_>>();
    if active.is_empty() {
        return Err("Selecione ao menos uma matriz para exportar.".into());
    }
    let total = active.len();
    let pages = page_count_for(total, layout);
    let mut on_item = |index: usize| progress(index, total);
    match format {
        OutputFormat::Pdf => {
            let stage = tempfile::NamedTempFile::new_in(destination)?;
            let surface =
                PdfSurface::for_stream(f64::from(WIDTH), f64::from(HEIGHT), stage.reopen()?)?;
            surface.restrict(cairo::PdfVersion::_1_4)?;
            {
                let cr = Context::new(&surface)?;
                for page in 0..pages {
                    document.draw_page(
                        &cr,
                        layout,
                        page,
                        &active,
                        FocusState {
                            selected: &[],
                            anchor: None,
                        },
                        &mut on_item,
                    )?;
                    cr.show_page()?;
                }
            }
            surface
                .finish_output_stream()
                .map_err(|error| error.error)?;
            surface.status()?;
            stage.as_file().sync_all()?;
            if !on_item(total) {
                return Err("Exportação cancelada".into());
            }
            stage.persist_noclobber(&target)?;
            Ok(target)
        }
        OutputFormat::Png | OutputFormat::Jpg => {
            let stage = tempfile::tempdir_in(destination)?;
            let prefix = if matches!(layout, Layout::Single) {
                "matriz"
            } else {
                "catalogo"
            };
            let digits = pages.to_string().len().max(3);
            for page in 0..pages {
                let path = stage.path().join(format!(
                    "{prefix}-{:0digits$}.{}",
                    page + 1,
                    format.extension()
                ));
                let surface = document.raster(f64::from(RESOLUTION), |cr| {
                    document.draw_page(
                        cr,
                        layout,
                        page,
                        &active,
                        FocusState {
                            selected: &[],
                            anchor: None,
                        },
                        &mut on_item,
                    )
                })?;
                write_image(surface, format, File::create(path)?)?;
            }
            if !on_item(total) {
                return Err("Exportação cancelada".into());
            }
            gio::File::for_path(stage.path()).move_(
                &gio::File::for_path(&target),
                gio::FileCopyFlags::NO_FALLBACK_FOR_MOVE | gio::FileCopyFlags::NOFOLLOW_SYMLINKS,
                gio::Cancellable::NONE,
                None,
            )?;
            let _ = stage.keep();
            Ok(target)
        }
    }
}

fn write_image(
    mut surface: ImageSurface,
    format: OutputFormat,
    mut file: impl Write,
) -> Result<()> {
    let (width, height) = (surface.width(), surface.height());
    match format {
        OutputFormat::Png => surface.write_to_png(&mut file)?,
        OutputFormat::Jpg => {
            let stride = surface.stride() as usize;
            let data = surface.data()?;
            let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
            for row in data.chunks_exact(stride) {
                for &pixel in row[..width as usize * 4].as_chunks::<4>().0 {
                    let value = u32::from_ne_bytes(pixel);
                    rgb.extend_from_slice(&[(value >> 16) as u8, (value >> 8) as u8, value as u8]);
                }
            }
            jpeg_encoder::Encoder::new(&mut file, 93).encode(
                &rgb,
                width as u16,
                height as u16,
                jpeg_encoder::ColorType::Rgb,
            )?;
        }
        OutputFormat::Pdf => unreachable!("PDF uses a multipage surface"),
    }
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        design_builder::Builder,
        pec::{Command, DecodeMode},
    };
    use std::fs;

    fn write_design(folder: &Path, name: &str, color: u32) -> PathBuf {
        let mut builder = Builder::new(color, DecodeMode::Simulation);
        builder.push(Command::Stitch, 40, 0, 0).unwrap();
        builder.push(Command::Stitch, 0, 30, 0).unwrap();
        builder.push(Command::ColorChange, 0, 0, 0x336699).unwrap();
        builder.push(Command::Stitch, -30, 20, 0).unwrap();
        builder.push(Command::Stitch, 20, 0, 0).unwrap();
        let design = builder.finish(0).unwrap();
        let path = folder.join(name);
        fs::write(&path, crate::pes_writer::encode(&design).unwrap()).unwrap();
        path
    }

    fn entries(folder: &Path, count: usize) -> Vec<Entry> {
        (0..count)
            .map(|index| {
                let path = write_design(
                    folder,
                    &format!("matriz-{index:02}.pes"),
                    0x112233 + index as u32 * 0x010101,
                );
                Entry::read(path)
            })
            .collect()
    }

    #[test]
    fn catalog_exports_paginated_pdf_and_image_sets() {
        let source = tempfile::tempdir().unwrap();
        let entries = entries(source.path(), 11);
        let document = Document::new("Coleção de teste", entries).unwrap();
        assert_eq!(document.len(), 11);
        assert_eq!(document.page_count(Layout::Single), 11);
        let grid = Layout::Grid { columns: 3 };
        assert!(document.page_count(grid) < document.len());
        assert!(document.page_count(grid) > 1);
        let list = Layout::List;
        assert!(document.page_count(list) < document.len());

        let preview = document.preview(grid, 0).unwrap();
        assert!(preview.starts_with(b"\x89PNG"));
        assert_ne!(preview, document.preview(Layout::Single, 0).unwrap());
        assert_ne!(preview, document.preview(list, 0).unwrap());
        assert_ne!(preview, document.preview(grid, 1).unwrap());
        document.set_title("Outro título");
        assert_eq!(document.title(), "Outro título");
        assert_ne!(preview, document.preview(grid, 0).unwrap());

        let out = tempfile::tempdir().unwrap();
        for (format, magic) in [
            (OutputFormat::Pdf, b"%PDF-".as_slice()),
            (OutputFormat::Png, b"\x89PNG".as_slice()),
            (OutputFormat::Jpg, b"\xff\xd8".as_slice()),
        ] {
            for (layout_index, layout) in [grid, list, Layout::Single].into_iter().enumerate() {
                let name = format!("catalogo-{}-{layout_index}", format.extension());
                let mut progress = Vec::new();
                let path = export(&document, out.path(), &name, format, layout, |i, n| {
                    progress.push((i, n));
                    true
                })
                .unwrap();
                assert_eq!(progress, (0..=11).map(|i| (i, 11)).collect::<Vec<_>>());
                if matches!(format, OutputFormat::Pdf) {
                    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("pdf"));
                    let bytes = fs::read(&path).unwrap();
                    assert!(bytes.starts_with(magic));
                    let count = format!("/Count {}", document.page_count(layout));
                    assert!(
                        bytes
                            .windows(count.len())
                            .any(|window| window == count.as_bytes()),
                        "missing PDF page count {count}"
                    );
                } else {
                    assert!(path.is_dir());
                    let files = fs::read_dir(&path).unwrap().count();
                    assert_eq!(files, document.page_count(layout));
                    let first = fs::read_dir(&path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path())
                        .min()
                        .unwrap();
                    assert!(fs::read(first).unwrap().starts_with(magic));
                }
            }
        }
    }

    #[test]
    fn included_selection_controls_preview_pages_and_export() {
        let source = tempfile::tempdir().unwrap();
        let entries = entries(source.path(), 3);
        let document = Document::new("Seleção", entries).unwrap();
        let summaries = document.summaries();
        assert_eq!(summaries.len(), 3);
        assert!(summaries.iter().all(|summary| summary.included));
        assert_eq!(summaries[0].title, "matriz-00.pes");
        assert!(summaries[0].detail.contains("mm"));

        let preview_all = document.preview(Layout::Single, 1).unwrap();
        document.set_included(1, false);
        assert_eq!(document.included_count(), 2);
        assert_eq!(document.len(), 3);
        assert_eq!(document.page_count(Layout::Single), 2);
        assert_eq!(document.preview_page_count(Layout::Single), 3);
        assert!(document.is_included(0));
        assert!(!document.is_included(1));
        assert!(!document.summaries()[1].included);
        let preview_excluded = document.preview(Layout::Single, 1).unwrap();
        assert!(preview_excluded.starts_with(b"\x89PNG"));
        assert_ne!(preview_all, preview_excluded);
        let preview_focused = document
            .preview_focused(Layout::Single, 1, Some(1))
            .unwrap();
        assert_ne!(preview_excluded, preview_focused);
        assert_eq!(document.page_of(Layout::Single, 1), Some(1));
        assert!(!document.summary(1).unwrap().included);
        assert_eq!(document.hit_test(Layout::Single, 1, 300., 400.), Some(1));
        assert_eq!(document.hit_test(Layout::Single, 3, 300., 400.), None);
        let grid_two = Layout::Grid { columns: 2 };
        assert_eq!(
            document.hit_test(grid_two, 0, PAGE_MARGIN + 1., CONTENT_TOP + 1.),
            Some(0)
        );
        assert_eq!(document.hit_test(grid_two, 0, 1., 1.), None);
        assert_eq!(
            document.hit_test(Layout::List, 0, PAGE_MARGIN + 10., CONTENT_TOP + 10.),
            Some(0)
        );

        let out = tempfile::tempdir().unwrap();
        let mut progress = Vec::new();
        export(
            &document,
            out.path(),
            "selecao",
            OutputFormat::Pdf,
            Layout::Single,
            |index, total| {
                progress.push((index, total));
                true
            },
        )
        .unwrap();
        assert_eq!(progress, [(0, 2), (1, 2), (2, 2)]);
        let bytes = fs::read(out.path().join("selecao.pdf")).unwrap();
        assert!(bytes.windows(b"/Count 2".len()).any(|w| w == b"/Count 2"));

        document.set_all_included(false);
        assert_eq!(document.included_count(), 0);
        assert_eq!(document.page_count(Layout::List), 0);
        assert!(document.preview(Layout::Single, 0).is_ok());
        assert!(
            export(
                &document,
                out.path(),
                "vazio",
                OutputFormat::Pdf,
                Layout::Single,
                |_, _| true
            )
            .is_err()
        );
        document.set_all_included(true);
        assert_eq!(document.included_count(), 3);
        document.set_price_per_thousand(Some(35.));
        let summary = document.summary(0).unwrap();
        assert!(summary.value.unwrap().starts_with("R$ "));
        assert_eq!(format_brl(10.), "R$ 10,00");
        assert_eq!(format_brl(1234.5), "R$ 1.234,50");
        assert_ne!(preview_all, document.preview(Layout::Single, 1).unwrap());
        document.set_price_per_thousand(None);
        assert!(document.summary(0).unwrap().value.is_none());
    }

    #[test]
    fn rejects_empty_catalogs_bad_names_duplicates_and_cancellation() {
        let source = tempfile::tempdir().unwrap();
        assert!(Document::new("Vazia", vec![]).is_err());
        let entries = entries(source.path(), 3);
        let document = Document::new("Teste", entries).unwrap();
        let out = tempfile::tempdir().unwrap();
        for name in ["", " ", ".", "..", "a/b"] {
            assert!(
                export(
                    &document,
                    out.path(),
                    name,
                    OutputFormat::Pdf,
                    Layout::Single,
                    |_, _| true
                )
                .is_err()
            );
        }
        let pdf = export(
            &document,
            out.path(),
            "guia",
            OutputFormat::Pdf,
            Layout::Single,
            |_, _| true,
        )
        .unwrap();
        let before = fs::read(&pdf).unwrap();
        assert!(
            export(
                &document,
                out.path(),
                "guia",
                OutputFormat::Pdf,
                Layout::Single,
                |_, _| true
            )
            .is_err()
        );
        assert_eq!(fs::read(&pdf).unwrap(), before);
        assert!(
            export(
                &document,
                out.path(),
                "cancelado",
                OutputFormat::Png,
                Layout::Grid { columns: 2 },
                |index, _| index < 1
            )
            .is_err()
        );
        assert_eq!(
            fs::read_dir(out.path()).unwrap().count(),
            1,
            "cancelled image exports must not leave partial folders"
        );
    }
}
