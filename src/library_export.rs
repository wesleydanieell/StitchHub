use crate::{library::Entry, pec::Design, stitch_steps::rgb};
use cairo::{Context, Format, ImageSurface, PdfSurface};
use gtk::{gio, prelude::*};
use std::{
    collections::HashMap,
    f64::consts::PI,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const WIDTH: i32 = 595;
const HEIGHT: i32 = 842;
const RESOLUTION: i32 = 2;
const PAGE_MARGIN: f64 = 32.;
const CONTENT_TOP: f64 = 80.;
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Layout {
    Grid { columns: usize, card_size: CardSize },
    List,
    Single,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum CardSize {
    Compact,
    Standard,
    Large,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CatalogMode {
    Client,
    Internal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TemplateField {
    Price,
    Dimensions,
    Colors,
    Stitches,
    Time,
    Extension,
    CardDescription,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct LabelTemplates {
    pub price: String,
    pub dimensions: String,
    pub colors: String,
    pub stitches: String,
    pub time: String,
    pub extension: String,
    pub card_description: String,
}

impl Default for LabelTemplates {
    fn default() -> Self {
        Self {
            price: "Valor: {price}".into(),
            dimensions: "{dimensions}".into(),
            colors: "{colors} cores".into(),
            stitches: "{stitches} pontos".into(),
            time: "Tempo est.: ~{time}".into(),
            extension: ".{extension}".into(),
            card_description: String::new(),
        }
    }
}

impl LabelTemplates {
    pub(crate) fn get(&self, field: TemplateField) -> &str {
        match field {
            TemplateField::Price => &self.price,
            TemplateField::Dimensions => &self.dimensions,
            TemplateField::Colors => &self.colors,
            TemplateField::Stitches => &self.stitches,
            TemplateField::Time => &self.time,
            TemplateField::Extension => &self.extension,
            TemplateField::CardDescription => &self.card_description,
        }
    }

    pub(crate) fn set(&mut self, field: TemplateField, value: &str) {
        match field {
            TemplateField::Price => self.price = value.to_owned(),
            TemplateField::Dimensions => self.dimensions = value.to_owned(),
            TemplateField::Colors => self.colors = value.to_owned(),
            TemplateField::Stitches => self.stitches = value.to_owned(),
            TemplateField::Time => self.time = value.to_owned(),
            TemplateField::Extension => self.extension = value.to_owned(),
            TemplateField::CardDescription => self.card_description = value.to_owned(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MeasureUnit {
    Millimeters,
    Centimeters,
}

impl MeasureUnit {
    fn divisor(self) -> f64 {
        match self {
            Self::Millimeters => 10.,
            Self::Centimeters => 100.,
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Millimeters => "mm",
            Self::Centimeters => "cm",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CatalogFields {
    pub dimensions: bool,
    pub colors: bool,
    pub stitches: bool,
    pub estimated_time: bool,
    pub extension: bool,
    pub value: bool,
}

impl CatalogFields {
    pub(crate) fn defaults_for(mode: CatalogMode) -> Self {
        match mode {
            CatalogMode::Client => Self {
                dimensions: true,
                colors: true,
                stitches: false,
                estimated_time: false,
                extension: false,
                value: true,
            },
            CatalogMode::Internal => Self {
                dimensions: true,
                colors: true,
                stitches: true,
                estimated_time: true,
                extension: false,
                value: true,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct CatalogOptions {
    pub fields: CatalogFields,
    pub unit: MeasureUnit,
    pub round_size: bool,
    pub round_price: bool,
    pub show_average_price: bool,
    pub auto_price_per_thousand: bool,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
}

impl Default for CatalogOptions {
    fn default() -> Self {
        Self {
            fields: CatalogFields::defaults_for(CatalogMode::Client),
            unit: MeasureUnit::Millimeters,
            round_size: false,
            round_price: false,
            show_average_price: false,
            auto_price_per_thousand: false,
            min_price: None,
            max_price: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DetailKind {
    Dimensions,
    Colors,
    Stitches,
    Time,
    Value,
    Extension,
    Auxiliary,
}

struct DetailLine {
    kind: DetailKind,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DecorKind {
    Star,
    Sparkle,
    Snowflake,
    Flower,
    Heart,
    Leaf,
    Circle,
    Ribbon,
    Gift,
    Tree,
    Moon,
    Corner,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DecorElement {
    pub kind: DecorKind,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub rotation: f64,
    pub color: u32,
    pub opacity: f64,
    pub above_content: bool,
}

impl DecorElement {
    pub(crate) fn new(
        kind: DecorKind,
        x: f64,
        y: f64,
        size: f64,
        color: u32,
        opacity: f64,
        above_content: bool,
    ) -> Self {
        Self {
            kind,
            x,
            y,
            size,
            rotation: 0.,
            color,
            opacity,
            above_content,
        }
    }
}

#[derive(Clone)]
pub(crate) struct ImageAsset {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl std::fmt::Debug for ImageAsset {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImageAsset")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

impl PartialEq for ImageAsset {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && Arc::ptr_eq(&self.rgba, &other.rgba)
    }
}

fn same_image(left: &Option<Arc<ImageAsset>>, right: &Option<Arc<ImageAsset>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}

#[derive(Clone)]
pub(crate) struct Style {
    pub mode: CatalogMode,
    pub page_background: u32,
    pub page_gradient: Option<(u32, u32)>,
    pub page_image: Option<Arc<ImageAsset>>,
    pub card_background: u32,
    pub card_image: Option<Arc<ImageAsset>>,
    pub preview_background: u32,
    pub text_color: u32,
    pub muted_color: u32,
    pub accent_color: u32,
    pub title_font: String,
    pub body_font: String,
    pub header_title_size: f64,
    pub header_title_color: u32,
    pub header_description_size: f64,
    pub header_description_color: u32,
    pub card_title_size: f64,
    pub card_title_color: u32,
    pub card_detail_size: f64,
    pub card_detail_color: u32,
    pub detail_dimensions_color: u32,
    pub detail_colors_color: u32,
    pub detail_stitches_color: u32,
    pub detail_time_color: u32,
    pub detail_value_color: u32,
    pub detail_extension_color: u32,
    pub detail_dimensions_size: f64,
    pub detail_colors_size: f64,
    pub detail_stitches_size: f64,
    pub detail_time_size: f64,
    pub detail_value_size: f64,
    pub detail_extension_size: f64,
    pub elements: Vec<DecorElement>,
}

impl Style {
    pub(crate) fn detail_color(&self, kind: DetailKind) -> u32 {
        detail_color(self, kind)
    }

    pub(crate) fn set_detail_color(&mut self, kind: DetailKind, color: u32) {
        match kind {
            DetailKind::Dimensions => self.detail_dimensions_color = color,
            DetailKind::Colors => self.detail_colors_color = color,
            DetailKind::Stitches => self.detail_stitches_color = color,
            DetailKind::Time => self.detail_time_color = color,
            DetailKind::Value => self.detail_value_color = color,
            DetailKind::Extension => self.detail_extension_color = color,
            DetailKind::Auxiliary => self.card_detail_color = color,
        }
    }

    pub(crate) fn detail_size(&self, kind: DetailKind) -> f64 {
        detail_size(self, kind)
    }

    pub(crate) fn set_detail_size(&mut self, kind: DetailKind, size: f64) {
        match kind {
            DetailKind::Dimensions => self.detail_dimensions_size = size,
            DetailKind::Colors => self.detail_colors_size = size,
            DetailKind::Stitches => self.detail_stitches_size = size,
            DetailKind::Time => self.detail_time_size = size,
            DetailKind::Value => self.detail_value_size = size,
            DetailKind::Extension => self.detail_extension_size = size,
            DetailKind::Auxiliary => self.card_detail_size = size,
        }
    }

    pub(crate) fn same_base(&self, other: &Self) -> bool {
        self.mode == other.mode
            && self.page_background == other.page_background
            && self.page_gradient == other.page_gradient
            && same_image(&self.page_image, &other.page_image)
            && self.elements == other.elements
            && self.card_background == other.card_background
            && same_image(&self.card_image, &other.card_image)
            && self.preview_background == other.preview_background
            && self.text_color == other.text_color
            && self.muted_color == other.muted_color
            && self.accent_color == other.accent_color
            && self.title_font == other.title_font
            && self.body_font == other.body_font
            && self.header_title_size == other.header_title_size
            && self.header_title_color == other.header_title_color
            && self.header_description_size == other.header_description_size
            && self.header_description_color == other.header_description_color
            && self.card_title_size == other.card_title_size
            && self.card_title_color == other.card_title_color
            && self.card_detail_size == other.card_detail_size
            && self.card_detail_color == other.card_detail_color
            && self.detail_dimensions_color == other.detail_dimensions_color
            && self.detail_colors_color == other.detail_colors_color
            && self.detail_stitches_color == other.detail_stitches_color
            && self.detail_time_color == other.detail_time_color
            && self.detail_value_color == other.detail_value_color
            && self.detail_extension_color == other.detail_extension_color
            && self.detail_dimensions_size == other.detail_dimensions_size
            && self.detail_colors_size == other.detail_colors_size
            && self.detail_stitches_size == other.detail_stitches_size
            && self.detail_time_size == other.detail_time_size
            && self.detail_value_size == other.detail_value_size
            && self.detail_extension_size == other.detail_extension_size
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            mode: CatalogMode::Client,
            page_background: 0xf4f5f7,
            page_gradient: None,
            page_image: None,
            card_background: 0xffffff,
            card_image: None,
            preview_background: 0xf3f0e8,
            text_color: 0x1f252b,
            muted_color: 0x5e6670,
            accent_color: 0x3584e4,
            title_font: "Sans".into(),
            body_font: "Sans".into(),
            header_title_size: 20.,
            header_title_color: 0x1f252b,
            header_description_size: 10.,
            header_description_color: 0x5e6670,
            card_title_size: 11.,
            card_title_color: 0x1f252b,
            card_detail_size: 9.,
            card_detail_color: 0x5e6670,
            detail_dimensions_color: 0x5e6670,
            detail_colors_color: 0x5e6670,
            detail_stitches_color: 0x5e6670,
            detail_time_color: 0x5e6670,
            detail_value_color: 0x5e6670,
            detail_extension_color: 0x1f252b,
            detail_dimensions_size: 9.,
            detail_colors_size: 9.,
            detail_stitches_size: 9.,
            detail_time_size: 9.,
            detail_value_size: 9.,
            detail_extension_size: 11.,
            elements: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Preset {
    Classic,
    Pink,
    Blue,
    Beige,
    Lavender,
    Green,
    Autumn,
    Easter,
    Christmas,
    NewYear,
    Navy,
    Paper,
}

impl Preset {
    pub(crate) const ALL: [Self; 12] = [
        Self::Classic,
        Self::Pink,
        Self::Blue,
        Self::Beige,
        Self::Lavender,
        Self::Green,
        Self::Autumn,
        Self::Easter,
        Self::Christmas,
        Self::NewYear,
        Self::Navy,
        Self::Paper,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Classic => "Clássico",
            Self::Pink => "Rosa",
            Self::Blue => "Azul",
            Self::Beige => "Bege",
            Self::Lavender => "Lavanda",
            Self::Green => "Verde",
            Self::Autumn => "Outono",
            Self::Easter => "Páscoa",
            Self::Christmas => "Natal",
            Self::NewYear => "Ano Novo",
            Self::Navy => "Marinho",
            Self::Paper => "Papel",
        }
    }

    pub(crate) fn style(self, mode: CatalogMode) -> Style {
        let width = f64::from(WIDTH);
        let height = f64::from(HEIGHT);
        let mut style = match self {
            Self::Classic => Style {
                mode,
                page_background: 0xf4f5f7,
                page_gradient: Some((0xf7f8fa, 0xe9edf3)),
                card_background: 0xffffff,
                preview_background: 0xf3f0e8,
                text_color: 0x1f252b,
                muted_color: 0x5e6670,
                accent_color: 0x3584e4,
                title_font: "Sans".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Pink => Style {
                mode,
                page_background: 0xffeef5,
                page_gradient: Some((0xfff4f8, 0xffe1ec)),
                card_background: 0xffffff,
                preview_background: 0xfff8fc,
                text_color: 0x462332,
                muted_color: 0x8a6273,
                accent_color: 0xd45a8a,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Blue => Style {
                mode,
                page_background: 0xedf4ff,
                page_gradient: Some((0xeff6ff, 0xdbeaff)),
                card_background: 0xffffff,
                preview_background: 0xf4f9ff,
                text_color: 0x17324d,
                muted_color: 0x52708c,
                accent_color: 0x2f6fba,
                title_font: "Sans".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Beige => Style {
                mode,
                page_background: 0xf5efe4,
                page_gradient: Some((0xfbf6ec, 0xefe1ca)),
                card_background: 0xfffdf8,
                preview_background: 0xf1e7d7,
                text_color: 0x4b3a2a,
                muted_color: 0x7c6a57,
                accent_color: 0xb58b5a,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Lavender => Style {
                mode,
                page_background: 0xf5f0ff,
                page_gradient: Some((0xf9f5ff, 0xe8dcfb)),
                card_background: 0xffffff,
                preview_background: 0xfbf8ff,
                text_color: 0x34254d,
                muted_color: 0x756391,
                accent_color: 0x8a63c9,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Green => Style {
                mode,
                page_background: 0xf1f9f1,
                page_gradient: Some((0xf4fbf4, 0xddeede)),
                card_background: 0xffffff,
                preview_background: 0xf6fbf5,
                text_color: 0x1f3b2c,
                muted_color: 0x5a7565,
                accent_color: 0x3c8d5a,
                title_font: "Sans".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Autumn => Style {
                mode,
                page_background: 0xf9f0e2,
                page_gradient: Some((0xfcf4e8, 0xf0d8bc)),
                card_background: 0xfffdf8,
                preview_background: 0xfbf3e5,
                text_color: 0x4a2e1f,
                muted_color: 0x8a6a52,
                accent_color: 0xc66a2b,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Easter => Style {
                mode,
                page_background: 0xfff6fb,
                page_gradient: Some((0xfff8fc, 0xeef9f3)),
                card_background: 0xfffffe,
                preview_background: 0xfffafd,
                text_color: 0x46364a,
                muted_color: 0x88728c,
                accent_color: 0xd98cae,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Christmas => Style {
                mode,
                page_background: 0xf2f8f3,
                page_gradient: Some((0xf5fbf5, 0xe1f0e3)),
                card_background: 0xffffff,
                preview_background: 0xf8fcf7,
                text_color: 0x1f3a2e,
                muted_color: 0x5e7369,
                accent_color: 0xb3261e,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::NewYear => Style {
                mode,
                page_background: 0x0d1729,
                page_gradient: Some((0x0b1326, 0x1a2d49)),
                card_background: 0x16243b,
                preview_background: 0x203150,
                text_color: 0xf7f2e4,
                muted_color: 0xb4bfd3,
                accent_color: 0xd9a441,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Navy => Style {
                mode,
                page_background: 0xedf2f8,
                page_gradient: Some((0xf0f4fa, 0xd8e2ef)),
                card_background: 0xffffff,
                preview_background: 0xf5f8fc,
                text_color: 0x172b45,
                muted_color: 0x566e88,
                accent_color: 0x1f4e79,
                title_font: "Sans".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
            Self::Paper => Style {
                mode,
                page_background: 0xfaf7f0,
                page_gradient: Some((0xfbf8f2, 0xefe8d8)),
                card_background: 0xfffcf5,
                preview_background: 0xf6f0e3,
                text_color: 0x3d352a,
                muted_color: 0x7b6d5a,
                accent_color: 0x9a7b4f,
                title_font: "Serif".into(),
                body_font: "Sans".into(),
                ..Style::default()
            },
        };
        let mut elements = Vec::new();
        let element = |list: &mut Vec<DecorElement>,
                       kind: DecorKind,
                       x: f64,
                       y: f64,
                       size: f64,
                       color: u32,
                       opacity: f64,
                       above: bool| {
            list.push(DecorElement::new(kind, x, y, size, color, opacity, above));
        };
        match self {
            Self::Classic => {}
            Self::Pink => {
                element(
                    &mut elements,
                    DecorKind::Flower,
                    42.,
                    48.,
                    40.,
                    0xd45a8a,
                    0.78,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 44.,
                    52.,
                    30.,
                    0xe38bb0,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    42.,
                    height - 50.,
                    32.,
                    0xe38bb0,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 42.,
                    height - 52.,
                    40.,
                    0xd45a8a,
                    0.78,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    76.,
                    height - 82.,
                    26.,
                    0x6aa86a,
                    0.62,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width - 78.,
                    90.,
                    22.,
                    0x6aa86a,
                    0.55,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Heart,
                    width - 68.,
                    72.,
                    20.,
                    0xd45a8a,
                    0.55,
                    true,
                );
                element(
                    &mut elements,
                    DecorKind::Heart,
                    64.,
                    84.,
                    16.,
                    0xd45a8a,
                    0.45,
                    true,
                );
            }
            Self::Blue => {
                for (x, y, rotation) in [
                    (34., 34., 0.),
                    (width - 34., 34., 90.),
                    (width - 34., height - 34., 180.),
                    (34., height - 34., 270.),
                ] {
                    let mut corner =
                        DecorElement::new(DecorKind::Corner, x, y, 42., 0x2f6fba, 0.68, false);
                    corner.rotation = rotation;
                    elements.push(corner);
                }
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    width / 2.,
                    30.,
                    22.,
                    0x2f6fba,
                    0.65,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    38.,
                    height / 2.,
                    16.,
                    0x6aa6e0,
                    0.5,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    width - 38.,
                    height / 2.,
                    16.,
                    0x6aa6e0,
                    0.5,
                    false,
                );
            }
            Self::Beige => {
                for (x, y, rotation) in [
                    (32., 32., 0.),
                    (width - 32., 32., 90.),
                    (width - 32., height - 32., 180.),
                    (32., height - 32., 270.),
                ] {
                    let mut corner =
                        DecorElement::new(DecorKind::Corner, x, y, 44., 0xb58b5a, 0.62, false);
                    corner.rotation = rotation;
                    elements.push(corner);
                }
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width / 2.,
                    30.,
                    24.,
                    0x8a9a62,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width / 2.,
                    height - 32.,
                    20.,
                    0x8a9a62,
                    0.45,
                    false,
                );
            }
            Self::Lavender => {
                element(
                    &mut elements,
                    DecorKind::Flower,
                    46.,
                    50.,
                    34.,
                    0x8a63c9,
                    0.74,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 46.,
                    52.,
                    26.,
                    0xb497e0,
                    0.66,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    48.,
                    height - 50.,
                    28.,
                    0xb497e0,
                    0.62,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 46.,
                    height - 52.,
                    34.,
                    0x8a63c9,
                    0.74,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Moon,
                    width - 70.,
                    84.,
                    24.,
                    0x8a63c9,
                    0.42,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    30.,
                    height / 2.,
                    18.,
                    0x8a63c9,
                    0.5,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    width - 30.,
                    height / 2.,
                    18.,
                    0x8a63c9,
                    0.5,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    80.,
                    96.,
                    20.,
                    0x7f9a72,
                    0.46,
                    false,
                );
            }
            Self::Green => {
                for (x, y) in [
                    (34., 34.),
                    (width - 34., 34.),
                    (width - 34., height - 34.),
                    (34., height - 34.),
                ] {
                    element(
                        &mut elements,
                        DecorKind::Leaf,
                        x,
                        y,
                        26.,
                        0x3c8d5a,
                        0.48,
                        false,
                    );
                }
                element(
                    &mut elements,
                    DecorKind::Flower,
                    46.,
                    height / 2.,
                    26.,
                    0x3c8d5a,
                    0.42,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 46.,
                    height / 2.,
                    26.,
                    0x3c8d5a,
                    0.42,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    width / 2.,
                    28.,
                    12.,
                    0x76b58a,
                    0.5,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    width / 2.,
                    height - 28.,
                    12.,
                    0x76b58a,
                    0.5,
                    false,
                );
            }
            Self::Autumn => {
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    42.,
                    48.,
                    30.,
                    0xc66a2b,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width - 46.,
                    54.,
                    24.,
                    0xd99a3d,
                    0.62,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width - 42.,
                    height - 50.,
                    32.,
                    0x8f4d28,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    46.,
                    height - 54.,
                    26.,
                    0xc66a2b,
                    0.62,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width / 2.,
                    28.,
                    22.,
                    0xd99a3d,
                    0.5,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    34.,
                    height / 2.,
                    10.,
                    0xd99a3d,
                    0.42,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    width - 34.,
                    height / 2.,
                    10.,
                    0xd99a3d,
                    0.42,
                    false,
                );
            }
            Self::Easter => {
                element(
                    &mut elements,
                    DecorKind::Flower,
                    44.,
                    52.,
                    34.,
                    0xd98cae,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 48.,
                    54.,
                    26.,
                    0xf0c26a,
                    0.65,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    46.,
                    height - 52.,
                    28.,
                    0xb497e0,
                    0.62,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Flower,
                    width - 44.,
                    height - 54.,
                    34.,
                    0xd98cae,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Heart,
                    70.,
                    100.,
                    16.,
                    0xd98cae,
                    0.48,
                    true,
                );
                element(
                    &mut elements,
                    DecorKind::Heart,
                    width - 70.,
                    100.,
                    14.,
                    0xf0c26a,
                    0.5,
                    true,
                );
                element(
                    &mut elements,
                    DecorKind::Ribbon,
                    width / 2.,
                    height - 36.,
                    28.,
                    0xd98cae,
                    0.62,
                    true,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    36.,
                    height / 2.,
                    10.,
                    0xb497e0,
                    0.45,
                    false,
                );
            }
            Self::Christmas => {
                element(
                    &mut elements,
                    DecorKind::Snowflake,
                    44.,
                    50.,
                    28.,
                    0xb3261e,
                    0.64,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Snowflake,
                    width - 46.,
                    68.,
                    22.,
                    0x2e7d4f,
                    0.55,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Snowflake,
                    60.,
                    height - 62.,
                    22.,
                    0x2e7d4f,
                    0.55,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Snowflake,
                    width - 44.,
                    height - 58.,
                    28.,
                    0xb3261e,
                    0.64,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Snowflake,
                    width / 2.,
                    28.,
                    18.,
                    0x2e7d4f,
                    0.48,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Gift,
                    54.,
                    height - 118.,
                    36.,
                    0xb3261e,
                    0.72,
                    true,
                );
                element(
                    &mut elements,
                    DecorKind::Tree,
                    width - 56.,
                    height - 120.,
                    44.,
                    0x2e7d4f,
                    0.75,
                    true,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    width / 2.,
                    36.,
                    20.,
                    0xb3261e,
                    0.75,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    36.,
                    88.,
                    12.,
                    0xd9a441,
                    0.55,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    width - 36.,
                    92.,
                    12.,
                    0xd9a441,
                    0.55,
                    false,
                );
            }
            Self::NewYear => {
                for (x, y, rotation) in [
                    (30., 30., 0.),
                    (width - 30., 30., 90.),
                    (width - 30., height - 30., 180.),
                    (30., height - 30., 270.),
                ] {
                    let mut corner =
                        DecorElement::new(DecorKind::Corner, x, y, 34., 0xd9a441, 0.52, false);
                    corner.rotation = rotation;
                    elements.push(corner);
                }
                element(
                    &mut elements,
                    DecorKind::Moon,
                    width - 72.,
                    68.,
                    30.,
                    0xf1e3b6,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    62.,
                    58.,
                    22.,
                    0xe0b04c,
                    0.85,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    88.,
                    86.,
                    11.,
                    0xf7f2e4,
                    0.55,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    44.,
                    96.,
                    18.,
                    0xe0b04c,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    width - 108.,
                    96.,
                    12.,
                    0xf7f2e4,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    width - 44.,
                    112.,
                    16.,
                    0xe0b04c,
                    0.62,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    58.,
                    height - 68.,
                    20.,
                    0xe0b04c,
                    0.68,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    92.,
                    height - 94.,
                    12.,
                    0xf7f2e4,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    width - 62.,
                    height - 64.,
                    24.,
                    0xe0b04c,
                    0.85,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    width - 98.,
                    height - 92.,
                    11.,
                    0xf7f2e4,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    34.,
                    66.,
                    6.,
                    0xf1e3b6,
                    0.38,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    width - 46.,
                    height - 112.,
                    8.,
                    0xf1e3b6,
                    0.34,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    width / 2.,
                    26.,
                    20.,
                    0xe0b04c,
                    0.68,
                    false,
                );
            }
            Self::Navy => {
                for (x, y, rotation) in [
                    (32., 32., 0.),
                    (width - 32., 32., 90.),
                    (width - 32., height - 32., 180.),
                    (32., height - 32., 270.),
                ] {
                    let mut corner =
                        DecorElement::new(DecorKind::Corner, x, y, 40., 0x1f4e79, 0.6, false);
                    corner.rotation = rotation;
                    elements.push(corner);
                }
                element(
                    &mut elements,
                    DecorKind::Circle,
                    width / 2.,
                    28.,
                    12.,
                    0x6f95bd,
                    0.45,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    40.,
                    height / 2.,
                    18.,
                    0x1f4e79,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Sparkle,
                    width - 40.,
                    height / 2.,
                    18.,
                    0x1f4e79,
                    0.52,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Star,
                    width / 2.,
                    height - 30.,
                    16.,
                    0x6f95bd,
                    0.5,
                    false,
                );
            }
            Self::Paper => {
                for (x, y, rotation) in [
                    (34., 34., 0.),
                    (width - 34., 34., 90.),
                    (width - 34., height - 34., 180.),
                    (34., height - 34., 270.),
                ] {
                    let mut corner =
                        DecorElement::new(DecorKind::Corner, x, y, 38., 0x9a7b4f, 0.45, false);
                    corner.rotation = rotation;
                    elements.push(corner);
                }
                element(
                    &mut elements,
                    DecorKind::Leaf,
                    width / 2.,
                    30.,
                    20.,
                    0x8f9f6a,
                    0.45,
                    false,
                );
                element(
                    &mut elements,
                    DecorKind::Circle,
                    width / 2.,
                    height - 28.,
                    10.,
                    0x9a7b4f,
                    0.4,
                    false,
                );
            }
        }
        style.elements = elements;
        style.header_title_color = style.text_color;
        style.header_description_color = style.muted_color;
        style.card_title_color = style.text_color;
        style.card_detail_color = style.muted_color;
        style.detail_dimensions_color = style.muted_color;
        style.detail_colors_color = style.muted_color;
        style.detail_stitches_color = style.muted_color;
        style.detail_time_color = style.muted_color;
        style.detail_value_color = style.muted_color;
        style.detail_extension_color = style.text_color;
        style
    }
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

    fn stem(&self) -> String {
        self.path
            .file_stem()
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

    fn extension_raw(&self) -> String {
        self.path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_owned()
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PreviewKey {
    generation: u64,
    layout: Layout,
    page: usize,
}

pub(crate) struct Document {
    title: Mutex<String>,
    description: Mutex<String>,
    items: Vec<Item>,
    included: Mutex<Vec<bool>>,
    price_per_thousand: Mutex<Option<f64>>,
    options: Mutex<CatalogOptions>,
    templates: Mutex<LabelTemplates>,
    style: Mutex<Style>,
    generation: Mutex<u64>,
    preview_cache: Mutex<HashMap<PreviewKey, Arc<Vec<u8>>>>,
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
            description: Mutex::new(String::new()),
            items,
            included: Mutex::new(included),
            price_per_thousand: Mutex::new(None),
            options: Mutex::new(CatalogOptions::default()),
            templates: Mutex::new(LabelTemplates::default()),
            style: Mutex::new(Style::default()),
            generation: Mutex::new(0),
            preview_cache: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn style(&self) -> Style {
        self.style
            .lock()
            .map(|style| style.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_style(&self, style: Style) -> bool {
        let mut mode_change = None;
        let changed = if let Ok(mut current) = self.style.lock() {
            let changed = !current.same_base(&style);
            if current.mode != style.mode {
                mode_change = Some((current.mode, style.mode));
            }
            *current = style;
            changed
        } else {
            true
        };
        if let Some((old_mode, new_mode)) = mode_change
            && let Ok(mut options) = self.options.lock()
            && options.fields == CatalogFields::defaults_for(old_mode)
        {
            options.fields = CatalogFields::defaults_for(new_mode);
        }
        if changed {
            self.invalidate_preview();
        }
        changed
    }

    pub(crate) fn options(&self) -> CatalogOptions {
        self.options
            .lock()
            .map(|options| *options)
            .unwrap_or_default()
    }

    pub(crate) fn fields(&self) -> CatalogFields {
        self.options().fields
    }

    pub(crate) fn templates(&self) -> LabelTemplates {
        self.templates
            .lock()
            .map(|templates| templates.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_template(&self, field: TemplateField, template: &str) {
        let changed = if let Ok(mut current) = self.templates.lock() {
            let mut next = current.clone();
            next.set(field, template);
            let changed = next != *current;
            *current = next;
            changed
        } else {
            false
        };
        if changed {
            self.invalidate_preview();
        }
    }

    pub(crate) fn preview_template(&self, template: &str) -> String {
        let index = self.included_indices().into_iter().next().unwrap_or(0);
        self.items
            .get(index)
            .map(|item| self.render_template(template, item))
            .unwrap_or_default()
    }

    fn update_options(&self, update: impl FnOnce(&mut CatalogOptions)) {
        let changed = if let Ok(mut options) = self.options.lock() {
            let mut next = *options;
            update(&mut next);
            next.min_price = next
                .min_price
                .filter(|value| value.is_finite() && *value >= 0.);
            next.max_price = next
                .max_price
                .filter(|value| value.is_finite() && *value >= 0.);
            if let (Some(min), Some(max)) = (next.min_price, next.max_price)
                && min > max
            {
                next.min_price = Some(max);
                next.max_price = Some(min);
            }
            let changed = next != *options;
            *options = next;
            changed
        } else {
            false
        };
        if changed {
            self.invalidate_preview();
        }
    }

    pub(crate) fn set_fields(&self, fields: CatalogFields) {
        self.update_options(|options| options.fields = fields);
    }

    pub(crate) fn set_unit(&self, unit: MeasureUnit) {
        self.update_options(|options| options.unit = unit);
    }

    pub(crate) fn set_round_size(&self, round_size: bool) {
        self.update_options(|options| options.round_size = round_size);
    }

    pub(crate) fn set_round_price(&self, round_price: bool) {
        self.update_options(|options| options.round_price = round_price);
    }

    pub(crate) fn set_auto_price_per_thousand(&self, automatic: bool) {
        self.update_options(|options| options.auto_price_per_thousand = automatic);
    }

    pub(crate) fn set_show_average_price(&self, show: bool) {
        self.update_options(|options| options.show_average_price = show);
    }

    pub(crate) fn set_price_range(&self, min: Option<f64>, max: Option<f64>) {
        self.update_options(|options| {
            options.min_price = min;
            options.max_price = max;
        });
    }

    fn invalidate_preview(&self) {
        if let Ok(mut generation) = self.generation.lock() {
            *generation = generation.wrapping_add(1);
        }
        if let Ok(mut cache) = self.preview_cache.lock() {
            cache.clear();
        }
    }

    pub(crate) fn preview_generation(&self) -> u64 {
        self.generation.lock().map(|value| *value).unwrap_or(0)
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
                detail: self.summary_detail(item),
                included,
                value: self.item_value_label(item),
            })
            .collect()
    }

    pub(crate) fn summary(&self, index: usize) -> Option<Summary> {
        let item = self.items.get(index)?;
        Some(Summary {
            title: item.title(),
            detail: self.summary_detail(item),
            included: self.is_included(index),
            value: self.item_value_label(item),
        })
    }

    pub(crate) fn set_price_per_thousand(&self, price: Option<f64>) {
        if let Ok(mut current) = self.price_per_thousand.lock() {
            *current = price.filter(|value| value.is_finite() && *value >= 0.);
        }
        self.invalidate_preview();
    }

    pub(crate) fn price_per_thousand(&self) -> Option<f64> {
        *self.price_per_thousand.lock().ok()?
    }

    fn included_stitch_range(&self) -> Option<(usize, usize)> {
        let included = self.included_indices();
        let mut range: Option<(usize, usize)> = None;
        for index in included {
            let stitches = self.items[index].stitches;
            range = Some(match range {
                Some((min, max)) => (min.min(stitches), max.max(stitches)),
                None => (stitches, stitches),
            });
        }
        range
    }

    pub(crate) fn auto_price_per_thousand(&self) -> Option<f64> {
        let options = self.options();
        if !options.auto_price_per_thousand {
            return None;
        }
        let (min_stitches, max_stitches) = self.included_stitch_range()?;
        let min_price = options.min_price?;
        let max_price = options.max_price?;
        debug_assert!(max_stitches >= min_stitches);
        let spread = (max_stitches - min_stitches) as f64;
        (spread > 0.).then_some((max_price - min_price) / (spread / 1000.))
    }

    pub(crate) fn effective_price_per_thousand(&self) -> Option<f64> {
        if self.options().auto_price_per_thousand {
            self.auto_price_per_thousand()
        } else {
            self.price_per_thousand()
        }
    }

    fn item_value(&self, item: &Item) -> Option<f64> {
        let options = self.options();
        let raw = if options.auto_price_per_thousand {
            let (min_stitches, max_stitches) = self.included_stitch_range()?;
            let min_price = options.min_price?;
            let max_price = options.max_price?;
            if max_stitches > min_stitches {
                let span = (max_stitches - min_stitches) as f64;
                let position = item.stitches as f64 - min_stitches as f64;
                min_price + (max_price - min_price) * (position / span)
            } else {
                min_price
            }
        } else {
            let price = self.price_per_thousand()?;
            item.stitches as f64 / 1000.0 * price
        };
        let mut value = raw;
        let (min, max) = match (options.min_price, options.max_price) {
            (Some(min), Some(max)) if min > max => (Some(max), Some(min)),
            (min, max) => (min, max),
        };
        if let Some(max) = max {
            value = value.min(max);
        }
        if let Some(min) = min {
            value = value.max(min);
        }
        if options.round_price {
            value = value.round();
        }
        if let Some(max) = max {
            value = value.min(max);
        }
        if let Some(min) = min {
            value = value.max(min);
        }
        Some(value)
    }

    fn item_value_label(&self, item: &Item) -> Option<String> {
        self.item_value(item).map(format_brl)
    }

    pub(crate) fn average_price(&self) -> Option<f64> {
        let included = self.included_indices();
        let mut sum = 0.;
        let mut count = 0usize;
        for index in included {
            if let Some(value) = self.item_value(&self.items[index]) {
                sum += value;
                count += 1;
            }
        }
        (count > 0).then_some(sum / count as f64)
    }

    fn format_dimensions(&self, item: &Item) -> String {
        format_dimensions(item.width, item.height, self.options())
    }

    #[cfg(test)]
    #[cfg(test)]
    fn display_title(&self, item: &Item) -> String {
        if self.options().fields.extension {
            format!("{}{}", item.stem(), self.extension_suffix(item))
        } else {
            item.stem()
        }
    }

    fn extension_suffix(&self, item: &Item) -> String {
        if !self.options().fields.extension {
            return String::new();
        }
        let template = self.templates().extension;
        self.render_template(&template, item)
    }

    fn token_value(&self, name: &str, item: &Item) -> Option<String> {
        match name {
            "title" => Some(item.title()),
            "name" => Some(item.stem()),
            "extension" => Some(item.extension_raw()),
            "dimensions" => Some(self.format_dimensions(item)),
            "width" => Some(format_measure(item.width, self.options())),
            "height" => Some(format_measure(item.height, self.options())),
            "colors" => Some(item.colors.to_string()),
            "stitches" => Some(item.stitches.to_string()),
            "time" => {
                let seconds = crate::timing::Timing::REFERENCE.estimate(item.stitches, item.colors);
                Some(crate::timing::duration(seconds))
            }
            "price" => self.item_value_label(item),
            _ => None,
        }
    }

    fn render_template(&self, template: &str, item: &Item) -> String {
        render_template_with(template, |key| self.token_value(key, item))
    }

    fn item_detail_lines(&self, item: &Item) -> Vec<DetailLine> {
        let fields = self.options().fields;
        let templates = self.templates();
        let mut lines = Vec::new();
        if !item.has_preview {
            lines.push(DetailLine {
                kind: DetailKind::Auxiliary,
                text: "Sem prévia".into(),
            });
        } else {
            if fields.dimensions {
                let text = self.render_template(&templates.dimensions, item);
                if !text.is_empty() {
                    lines.push(DetailLine {
                        kind: DetailKind::Dimensions,
                        text,
                    });
                }
            }
            if fields.stitches {
                let text = self.render_template(&templates.stitches, item);
                if !text.is_empty() {
                    lines.push(DetailLine {
                        kind: DetailKind::Stitches,
                        text,
                    });
                }
            }
            if fields.colors {
                let text = self.render_template(&templates.colors, item);
                if !text.is_empty() {
                    lines.push(DetailLine {
                        kind: DetailKind::Colors,
                        text,
                    });
                }
            }
            if fields.estimated_time {
                let text = self.render_template(&templates.time, item);
                if !text.is_empty() {
                    lines.push(DetailLine {
                        kind: DetailKind::Time,
                        text,
                    });
                }
            }
        }
        if fields.value && self.item_value_label(item).is_some() {
            let text = self.render_template(&templates.price, item);
            if !text.is_empty() {
                lines.push(DetailLine {
                    kind: DetailKind::Value,
                    text,
                });
            }
        }
        if !templates.card_description.trim().is_empty() {
            let text = self.render_template(&templates.card_description, item);
            if !text.is_empty() {
                lines.push(DetailLine {
                    kind: DetailKind::Auxiliary,
                    text,
                });
            }
        }
        lines
    }

    fn metadata_lines(&self, item: &Item) -> Vec<String> {
        self.item_detail_lines(item)
            .into_iter()
            .filter(|line| line.kind != DetailKind::Value)
            .map(|line| line.text)
            .collect()
    }

    fn summary_detail(&self, item: &Item) -> String {
        let lines = self.metadata_lines(item);
        if lines.is_empty() {
            item.title()
        } else {
            lines.join(" · ")
        }
    }

    pub(crate) fn page_of(&self, layout: Layout, index: usize) -> Option<usize> {
        if index >= self.items.len() {
            return None;
        }
        Some(match layout {
            Layout::Single => index,
            Layout::List => index / list_metrics().rows,
            Layout::Grid { columns, card_size } => {
                index / self.grid_metrics(columns, card_size).per_page
            }
        })
    }

    pub(crate) fn set_included(&self, index: usize, included: bool) {
        let changed = if let Ok(mut flags) = self.included.lock()
            && let Some(flag) = flags.get_mut(index)
        {
            let changed = *flag != included;
            *flag = included;
            changed
        } else {
            false
        };
        if changed {
            self.invalidate_preview();
        }
    }

    pub(crate) fn set_all_included(&self, included: bool) {
        let changed = if let Ok(mut flags) = self.included.lock() {
            let changed = flags.iter().any(|flag| *flag != included);
            flags.fill(included);
            changed
        } else {
            false
        };
        if changed {
            self.invalidate_preview();
        }
    }

    fn price_available(&self, options: &CatalogOptions) -> bool {
        if options.auto_price_per_thousand {
            options.min_price.is_some()
                && options.max_price.is_some()
                && self.included_stitch_range().is_some()
        } else {
            self.price_per_thousand().is_some()
        }
    }

    fn detail_lines(&self) -> usize {
        let options = self.options();
        let fields = options.fields;
        let templates = self.templates();
        let has = |template: &str| !template.trim().is_empty();
        let value =
            usize::from(fields.value && self.price_available(&options) && has(&templates.price));
        let description = usize::from(has(&templates.card_description));
        let preview_lines = usize::from(fields.dimensions && has(&templates.dimensions))
            + usize::from(fields.stitches && has(&templates.stitches))
            + usize::from(fields.colors && has(&templates.colors))
            + usize::from(fields.estimated_time && has(&templates.time))
            + value
            + description;
        let placeholder_lines = 1 + value + description;
        preview_lines.max(placeholder_lines).max(1)
    }

    fn grid_title_size(&self, style: &Style) -> f64 {
        if self.options().fields.extension {
            style.card_title_size.max(style.detail_extension_size)
        } else {
            style.card_title_size
        }
    }

    fn max_detail_size(&self, style: &Style) -> f64 {
        let options = self.options();
        let fields = options.fields;
        let mut size = style.card_detail_size;
        if fields.dimensions {
            size = size.max(style.detail_dimensions_size);
        }
        if fields.colors {
            size = size.max(style.detail_colors_size);
        }
        if fields.stitches {
            size = size.max(style.detail_stitches_size);
        }
        if fields.estimated_time {
            size = size.max(style.detail_time_size);
        }
        if fields.value && self.price_available(&options) {
            size = size.max(style.detail_value_size);
        }
        size
    }

    fn grid_metrics(&self, columns: usize, card_size: CardSize) -> GridMetrics {
        let style = self.style();
        grid_metrics(
            columns,
            card_size,
            self.detail_lines(),
            self.grid_title_size(&style),
            self.max_detail_size(&style),
        )
    }

    fn page_count_for(&self, items: usize, layout: Layout) -> usize {
        let style = self.style();
        page_count_for(
            items,
            layout,
            self.detail_lines(),
            self.grid_title_size(&style),
            self.max_detail_size(&style),
        )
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
        self.invalidate_preview();
    }

    pub(crate) fn description(&self) -> String {
        self.description
            .lock()
            .map(|description| description.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_description(&self, description: &str) {
        if let Ok(mut current) = self.description.lock() {
            *current = description.trim().to_owned();
        }
        self.invalidate_preview();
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
        self.page_count_for(self.included_count(), layout)
    }

    pub(crate) fn preview_page_count(&self, layout: Layout) -> usize {
        self.page_count_for(self.items.len(), layout)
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

    #[cfg(test)]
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
                FocusState {
                    selected,
                    anchor,
                    preview: true,
                    elements: true,
                },
                &mut |_| true,
            )
        })?;
        let mut png = Vec::new();
        surface.write_to_png(&mut png)?;
        Ok(png)
    }

    pub(crate) fn preview_base(&self, layout: Layout, page: usize) -> Result<Arc<Vec<u8>>> {
        if page >= self.preview_page_count(layout) {
            return Err("Página do catálogo fora do intervalo.".into());
        }
        let generation = self.preview_generation();
        let key = PreviewKey {
            generation,
            layout,
            page,
        };
        if let Ok(cache) = self.preview_cache.lock()
            && let Some(png) = cache.get(&key)
        {
            return Ok(png.clone());
        }
        let entries = (0..self.items.len())
            .map(|index| (index, true))
            .collect::<Vec<_>>();
        let surface = self.raster(1.25, |cr| {
            self.draw_page(
                cr,
                layout,
                page,
                &entries,
                FocusState {
                    selected: &[],
                    anchor: None,
                    preview: false,
                    elements: true,
                },
                &mut |_| true,
            )
        })?;
        let mut png = Vec::new();
        surface.write_to_png(&mut png)?;
        let png = Arc::new(png);
        if self.preview_generation() == generation
            && let Ok(mut cache) = self.preview_cache.lock()
        {
            cache.insert(key, png.clone());
        }
        Ok(png)
    }

    pub(crate) fn draw_overlays(
        &self,
        cr: &Context,
        layout: Layout,
        page: usize,
        selected: &[usize],
        anchor: Option<usize>,
    ) -> Result<()> {
        if page >= self.preview_page_count(layout) {
            return Ok(());
        }
        let flags = self.included_flags();
        let style = self.style();
        match layout {
            Layout::Grid { columns, card_size } => {
                let metrics = self.grid_metrics(columns, card_size);
                let start = page * metrics.per_page;
                let end = (start + metrics.per_page).min(self.items.len());
                for (slot, index) in (start..end).enumerate() {
                    let column = slot % metrics.columns;
                    let row = slot / metrics.columns;
                    let x = PAGE_MARGIN + column as f64 * (metrics.card_width + GRID_GAP);
                    let y = CONTENT_TOP + row as f64 * (metrics.card_height + GRID_GAP);
                    let included = flags.get(index).copied().unwrap_or(false);
                    if !included {
                        draw_excluded_overlay(
                            cr,
                            x,
                            y,
                            metrics.card_width,
                            metrics.card_height,
                            "Excluída",
                            style.page_background,
                        )?;
                    }
                    draw_selection_badge(cr, x + metrics.card_width - 13., y + 13., 7.5, included)?;
                    if selected.contains(&index) {
                        draw_focus_ring(
                            cr,
                            x,
                            y,
                            metrics.card_width,
                            metrics.card_height,
                            8.,
                            if anchor == Some(index) { 3.4 } else { 2.2 },
                        )?;
                    }
                }
            }
            Layout::List => {
                let metrics = list_metrics();
                let start = page * metrics.rows;
                let end = (start + metrics.rows).min(self.items.len());
                let width = f64::from(WIDTH) - 2. * PAGE_MARGIN;
                for (row, index) in (start..end).enumerate() {
                    let y = CONTENT_TOP + row as f64 * (LIST_ROW_HEIGHT + LIST_GAP);
                    let included = flags.get(index).copied().unwrap_or(false);
                    if !included {
                        draw_excluded_overlay(
                            cr,
                            PAGE_MARGIN,
                            y,
                            width,
                            LIST_ROW_HEIGHT,
                            "Excluída",
                            style.page_background,
                        )?;
                    }
                    draw_selection_badge(
                        cr,
                        f64::from(WIDTH) - PAGE_MARGIN - 48.,
                        y + LIST_ROW_HEIGHT / 2.,
                        7.5,
                        included,
                    )?;
                    if selected.contains(&index) {
                        draw_focus_ring(
                            cr,
                            PAGE_MARGIN,
                            y,
                            width,
                            LIST_ROW_HEIGHT,
                            8.,
                            if anchor == Some(index) { 3.4 } else { 2.2 },
                        )?;
                    }
                }
            }
            Layout::Single => {
                let included = flags.get(page).copied().unwrap_or(false);
                let art_rect = (PAGE_MARGIN, 160., f64::from(WIDTH) - 2. * PAGE_MARGIN, 500.);
                if !included {
                    draw_excluded_overlay(
                        cr,
                        art_rect.0,
                        art_rect.1,
                        art_rect.2,
                        art_rect.3,
                        "Matriz excluída",
                        style.page_background,
                    )?;
                }
                draw_selection_badge(
                    cr,
                    art_rect.0 + art_rect.2 - 18.,
                    art_rect.1 + 18.,
                    10.,
                    included,
                )?;
                if selected.contains(&page) {
                    draw_focus_ring(
                        cr,
                        art_rect.0,
                        art_rect.1,
                        art_rect.2,
                        art_rect.3,
                        5.,
                        if anchor == Some(page) { 3.6 } else { 2.4 },
                    )?;
                }
            }
        }
        Ok(())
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
            Layout::Grid { columns, card_size } => {
                let metrics = self.grid_metrics(columns, card_size);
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

    #[cfg(test)]
    fn item_lines(&self, item: &Item) -> Vec<String> {
        self.item_detail_lines(item)
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    #[cfg(test)]
    fn list_lines(&self, item: &Item) -> (String, String) {
        let lines = self.item_lines(item);
        let mut lines = lines.into_iter();
        let first = lines.next().unwrap_or_default();
        let rest = lines.collect::<Vec<_>>().join(" · ");
        (first, rest)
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
        let pages = self.page_count_for(entries.len(), layout);
        let selected = entries.iter().filter(|(_, included)| *included).count();
        let title = self.title();
        let style = self.style();
        self.draw_background(cr, &style)?;
        if focus.elements {
            self.draw_elements_layer(cr, &style, false)?;
        }
        self.draw_header(cr, &style, &title, selected, entries.len(), pages)?;
        let context = PageContext {
            cr,
            style: &style,
            page,
            entries,
            focus,
        };
        match layout {
            Layout::Grid { columns, card_size } => {
                let metrics = self.grid_metrics(columns, card_size);
                self.draw_grid(&context, &metrics, on_item)?;
            }
            Layout::List => self.draw_list(&context, on_item)?,
            Layout::Single => {
                if !on_item(page) {
                    return Err("Exportação cancelada".into());
                }
                let (index, included) = entries[page];
                self.draw_single(&context, index, included)?;
            }
        }
        self.draw_footer(cr, &style, page, pages)?;
        if focus.elements {
            self.draw_elements_layer(cr, &style, true)?;
        }
        Ok(())
    }

    fn draw_elements_layer(&self, cr: &Context, style: &Style, above: bool) -> Result<()> {
        for element in &style.elements {
            if element.above_content == above {
                draw_element(cr, element)?;
            }
        }
        Ok(())
    }

    fn draw_background(&self, cr: &Context, style: &Style) -> Result<()> {
        if let Some((top, bottom)) = style.page_gradient {
            let channel = |color: u32, shift: u32| f64::from((color >> shift) & 255) / 255.;
            let gradient = cairo::LinearGradient::new(0., 0., 0., f64::from(HEIGHT));
            gradient.add_color_stop_rgb(0., channel(top, 16), channel(top, 8), channel(top, 0));
            gradient.add_color_stop_rgb(
                1.,
                channel(bottom, 16),
                channel(bottom, 8),
                channel(bottom, 0),
            );
            cr.set_source(&gradient)?;
            cr.paint()?;
        } else {
            set_color(cr, style.page_background, 1.);
            cr.paint()?;
        }
        if let Some(image) = style.page_image.as_deref() {
            paint_image_cover(cr, image, 0., 0., f64::from(WIDTH), f64::from(HEIGHT), 0.)?;
        }
        Ok(())
    }

    fn draw_header(
        &self,
        cr: &Context,
        style: &Style,
        title: &str,
        selected: usize,
        total: usize,
        pages: usize,
    ) -> Result<()> {
        let width = f64::from(WIDTH) - 2. * PAGE_MARGIN;
        select_font(cr, &style.title_font, style.header_title_size, true);
        set_color(cr, style.header_title_color, 1.);
        let title = fit_text(cr, &sanitize(title), width);
        cr.move_to(PAGE_MARGIN, 33.);
        cr.show_text(&title)?;
        select_font(cr, &style.body_font, style.header_description_size, false);
        set_color(cr, style.header_description_color, 1.);
        let count = if selected == total {
            format!("{total} {}", if total == 1 { "matriz" } else { "matrizes" })
        } else {
            format!("{selected} de {total} selecionadas")
        };
        let kind = match style.mode {
            CatalogMode::Client => "Catálogo de matrizes",
            CatalogMode::Internal => "Catálogo interno",
        };
        let options = self.options();
        let average = (options.show_average_price)
            .then(|| self.average_price().map(format_brl))
            .flatten()
            .map(|value| format!(" · Preço médio: {value}"))
            .unwrap_or_default();
        let description = sanitize(&self.description());
        let custom = description.trim();
        let subtitle = if custom.is_empty() {
            format!(
                "{kind} · {count}{average} · {pages} {}",
                if pages == 1 { "página" } else { "páginas" }
            )
        } else {
            format!("{custom}{average}")
        };
        let subtitle = fit_text(cr, &subtitle, width);
        cr.move_to(PAGE_MARGIN, 56.);
        cr.show_text(&subtitle)?;
        set_color(cr, style.muted_color, 0.35);
        cr.set_line_width(0.8);
        cr.move_to(PAGE_MARGIN, 67.);
        cr.line_to(f64::from(WIDTH) - PAGE_MARGIN, 67.);
        cr.stroke()?;
        Ok(())
    }

    fn draw_title(&self, cr: &Context, item: &Item, placement: TitlePlacement<'_>) -> Result<()> {
        let TitlePlacement {
            x,
            y,
            max_width,
            family,
            size,
            color,
            extension_color,
            extension_size,
        } = placement;
        if !self.options().fields.extension {
            select_font(cr, family, size, true);
            set_color(cr, color, 1.);
            let title = fit_text(cr, &sanitize(&item.stem()), max_width);
            cr.move_to(x, y);
            cr.show_text(&title)?;
            return Ok(());
        }
        let stem = sanitize(&item.stem());
        let suffix = self.extension_suffix(item);
        select_font(cr, family, size, true);
        if suffix.is_empty() {
            set_color(cr, color, 1.);
            let title = fit_text(cr, &stem, max_width);
            cr.move_to(x, y);
            cr.show_text(&title)?;
            return Ok(());
        }
        select_font(cr, family, extension_size, true);
        let suffix_width = cr.text_extents(&suffix)?.x_advance();
        if suffix_width + 6. >= max_width {
            select_font(cr, family, size, true);
            set_color(cr, color, 1.);
            let title = fit_text(cr, &format!("{stem}{suffix}"), max_width);
            cr.move_to(x, y);
            cr.show_text(&title)?;
            return Ok(());
        }
        select_font(cr, family, size, true);
        let stem = fit_text(cr, &stem, max_width - suffix_width);
        set_color(cr, color, 1.);
        cr.move_to(x, y);
        cr.show_text(&stem)?;
        let stem_width = cr.text_extents(&stem)?.x_advance();
        select_font(cr, family, extension_size, true);
        set_color(cr, extension_color, 1.);
        cr.move_to(x + stem_width, y);
        cr.show_text(&suffix)?;
        Ok(())
    }

    fn draw_footer(&self, cr: &Context, style: &Style, page: usize, pages: usize) -> Result<()> {
        select_font(cr, &style.body_font, 8.5, false);
        set_color(cr, style.muted_color, 0.9);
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
        ctx: &PageContext<'_>,
        metrics: &GridMetrics,
        on_item: &mut impl FnMut(usize) -> bool,
    ) -> Result<()> {
        let start = ctx.page * metrics.per_page;
        let end = (start + metrics.per_page).min(ctx.entries.len());
        for (slot, position) in (start..end).enumerate() {
            if !on_item(position) {
                return Err("Exportação cancelada".into());
            }
            let (index, included) = ctx.entries[position];
            let item = &self.items[index];
            let column = slot % metrics.columns;
            let row = slot / metrics.columns;
            let x = PAGE_MARGIN + column as f64 * (metrics.card_width + GRID_GAP);
            let y = CONTENT_TOP + row as f64 * (metrics.card_height + GRID_GAP);
            self.draw_grid_card(
                ctx.cr,
                item,
                CardStyle {
                    theme: ctx.style,
                    included,
                    selected: ctx.focus.selected.contains(&index),
                    anchor: ctx.focus.anchor == Some(index),
                    preview: ctx.focus.preview,
                },
                x,
                y,
                metrics,
            )?;
        }
        Ok(())
    }

    fn draw_grid_card(
        &self,
        cr: &Context,
        item: &Item,
        style: CardStyle<'_>,
        x: f64,
        y: f64,
        metrics: &GridMetrics,
    ) -> Result<()> {
        let CardStyle {
            theme,
            included,
            selected,
            anchor,
            preview,
        } = style;
        paint_card(cr, theme, x, y, metrics.card_width, metrics.card_height, 8.)?;

        let pad = 8.;
        let preview_width = (metrics.card_width - 2. * pad).max(8.);
        let preview_rect = (x + pad, y + pad, preview_width, metrics.preview_height);
        self.draw_art_loaded(cr, item, item.load_design(), preview_rect, theme)?;

        let text_x = x + pad + 1.;
        let text_width = (metrics.card_width - 2. * pad - 2.).max(10.);
        let title_y = y + pad + metrics.preview_height + 9. + metrics.title_size;
        self.draw_title(
            cr,
            item,
            TitlePlacement {
                x: text_x,
                y: title_y,
                max_width: text_width,
                family: &theme.title_font,
                size: theme.card_title_size.clamp(6., 24.),
                color: theme.card_title_color,
                extension_color: theme.detail_extension_color,
                extension_size: theme.detail_extension_size.clamp(6., 24.),
            },
        )?;

        let lines = self.item_detail_lines(item);
        for (line_index, line) in lines.iter().take(metrics.detail_lines).enumerate() {
            let value_line = line.kind == DetailKind::Value;
            let line_size = detail_size(theme, line.kind).clamp(5., 18.);
            select_font(cr, &theme.body_font, line_size, value_line);
            set_color(cr, detail_color(theme, line.kind), 1.);
            let fitted = fit_text(cr, &sanitize(&line.text), text_width);
            cr.move_to(
                text_x,
                title_y + metrics.detail_size * (1.35 + line_index as f64 * 1.25),
            );
            cr.show_text(&fitted)?;
        }
        if preview {
            if !included {
                draw_excluded_overlay(
                    cr,
                    x,
                    y,
                    metrics.card_width,
                    metrics.card_height,
                    "Excluída",
                    theme.page_background,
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
        }
        Ok(())
    }

    fn draw_list(
        &self,
        ctx: &PageContext<'_>,
        on_item: &mut impl FnMut(usize) -> bool,
    ) -> Result<()> {
        let metrics = list_metrics();
        let start = ctx.page * metrics.rows;
        let end = (start + metrics.rows).min(ctx.entries.len());
        let width = f64::from(WIDTH) - 2. * PAGE_MARGIN;
        let theme = ctx.style;
        for (row, position) in (start..end).enumerate() {
            if !on_item(position) {
                return Err("Exportação cancelada".into());
            }
            let (index, included) = ctx.entries[position];
            let item = &self.items[index];
            let y = CONTENT_TOP + row as f64 * (LIST_ROW_HEIGHT + LIST_GAP);
            paint_card(ctx.cr, theme, PAGE_MARGIN, y, width, LIST_ROW_HEIGHT, 8.)?;

            let thumb = 48.;
            self.draw_art_loaded(
                ctx.cr,
                item,
                item.load_design(),
                (PAGE_MARGIN + 8., y + 8., thumb, thumb),
                theme,
            )?;

            let text_x = PAGE_MARGIN + 66.;
            let text_width = (width - 66. - 56.).max(10.);
            let lines = self.item_detail_lines(item);

            let title_size = theme.card_title_size.clamp(8., 16.);
            self.draw_title(
                ctx.cr,
                item,
                TitlePlacement {
                    x: text_x,
                    y: y + 22.,
                    max_width: text_width,
                    family: &theme.title_font,
                    size: title_size,
                    color: theme.card_title_color,
                    extension_color: theme.detail_extension_color,
                    extension_size: theme.detail_extension_size.clamp(6., 24.),
                },
            )?;

            let detail_text = DetailTextStyle {
                style: theme,
                family: &theme.body_font,
                offset: 0.,
                min_size: 6.5,
                max_size: 13.,
            };
            if let Some(first) = lines.first() {
                draw_detail_segments(
                    ctx.cr,
                    detail_text,
                    &[(first.kind, first.text.as_str())],
                    text_x,
                    y + 38.,
                    text_width,
                )?;
            }
            if lines.len() > 1 {
                let rest = lines[1..]
                    .iter()
                    .map(|line| (line.kind, line.text.as_str()))
                    .collect::<Vec<_>>();
                draw_detail_segments(ctx.cr, detail_text, &rest, text_x, y + 54., text_width)?;
            }

            select_font(ctx.cr, &theme.body_font, 8.5, false);
            set_color(ctx.cr, detail_color(theme, DetailKind::Auxiliary), 0.8);
            let number = format!("#{:03}", position + 1);
            let number_width = ctx.cr.text_extents(&number)?.x_advance();
            ctx.cr
                .move_to(f64::from(WIDTH) - PAGE_MARGIN - 12. - number_width, y + 39.);
            ctx.cr.show_text(&number)?;
            if ctx.focus.preview {
                if !included {
                    draw_excluded_overlay(
                        ctx.cr,
                        PAGE_MARGIN,
                        y,
                        width,
                        LIST_ROW_HEIGHT,
                        "Excluída",
                        theme.page_background,
                    )?;
                }
                draw_selection_badge(
                    ctx.cr,
                    f64::from(WIDTH) - PAGE_MARGIN - 48.,
                    y + LIST_ROW_HEIGHT / 2.,
                    7.5,
                    included,
                )?;
                if ctx.focus.selected.contains(&index) {
                    draw_focus_ring(
                        ctx.cr,
                        PAGE_MARGIN,
                        y,
                        width,
                        LIST_ROW_HEIGHT,
                        8.,
                        if ctx.focus.anchor == Some(index) {
                            3.4
                        } else {
                            2.2
                        },
                    )?;
                }
            }
        }
        Ok(())
    }

    fn draw_single(&self, ctx: &PageContext<'_>, index: usize, included: bool) -> Result<()> {
        let item = &self.items[index];
        let theme = ctx.style;
        let width = f64::from(WIDTH) - 2. * PAGE_MARGIN;
        let title_size = (theme.card_title_size + 5.5).clamp(14., 26.);
        self.draw_title(
            ctx.cr,
            item,
            TitlePlacement {
                x: PAGE_MARGIN,
                y: 104.,
                max_width: width,
                family: &theme.title_font,
                size: title_size,
                color: theme.card_title_color,
                extension_color: theme.detail_extension_color,
                extension_size: (theme.detail_extension_size
                    + (title_size - theme.card_title_size))
                    .clamp(8., 32.),
            },
        )?;

        let lines = self.item_detail_lines(item);
        let position = format!("Matriz {} de {}", ctx.page + 1, ctx.entries.len());
        let mut metadata = lines
            .iter()
            .filter(|line| line.kind != DetailKind::Value)
            .map(|line| (line.kind, line.text.as_str()))
            .collect::<Vec<_>>();
        metadata.push((DetailKind::Auxiliary, position.as_str()));
        draw_detail_segments(
            ctx.cr,
            DetailTextStyle {
                style: theme,
                family: &theme.body_font,
                offset: 1.,
                min_size: 7.5,
                max_size: 15.,
            },
            &metadata,
            PAGE_MARGIN,
            124.,
            width,
        )?;
        if let Some(value) = lines.iter().find(|line| line.kind == DetailKind::Value) {
            select_font(
                ctx.cr,
                &theme.body_font,
                (detail_size(theme, DetailKind::Value) + 2.).clamp(9., 16.),
                true,
            );
            set_color(ctx.cr, detail_color(theme, DetailKind::Value), 1.);
            ctx.cr.move_to(PAGE_MARGIN, 143.);
            ctx.cr.show_text(&sanitize(&value.text))?;
        }

        let design = item.load_design();
        let art_rect = (PAGE_MARGIN, 160., width, 500.);
        self.draw_art_loaded(ctx.cr, item, design, art_rect, theme)?;
        if ctx.focus.preview {
            if !included {
                draw_excluded_overlay(
                    ctx.cr,
                    art_rect.0,
                    art_rect.1,
                    art_rect.2,
                    art_rect.3,
                    "Matriz excluída",
                    theme.page_background,
                )?;
            }
            draw_selection_badge(
                ctx.cr,
                art_rect.0 + art_rect.2 - 18.,
                art_rect.1 + 18.,
                10.,
                included,
            )?;
            if ctx.focus.selected.contains(&index) {
                draw_focus_ring(
                    ctx.cr,
                    art_rect.0,
                    art_rect.1,
                    art_rect.2,
                    art_rect.3,
                    5.,
                    if ctx.focus.anchor == Some(index) {
                        3.6
                    } else {
                        2.4
                    },
                )?;
            }
        }

        if self.options().fields.colors
            && let Some(design) = design
        {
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
            select_font(ctx.cr, &theme.body_font, 9., false);
            set_color(ctx.cr, theme.muted_color, 1.);
            ctx.cr.move_to(x, y - 7.);
            ctx.cr.show_text("Cores da matriz")?;
            for color in colors.into_iter().take(28) {
                rgb(ctx.cr, color);
                rounded_rectangle(ctx.cr, x, y, swatch, swatch, 3.);
                ctx.cr.fill_preserve()?;
                set_color(ctx.cr, theme.muted_color, 0.45);
                ctx.cr.set_line_width(0.6);
                ctx.cr.stroke()?;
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
        style: &Style,
    ) -> Result<()> {
        let (x, y, width, height) = rect;
        cr.save()?;
        rounded_rectangle(cr, x, y, width, height, 5.);
        let alpha = if style.card_image.is_some() {
            0.82
        } else {
            1.0
        };
        set_color(cr, style.preview_background, alpha);
        cr.fill_preserve()?;
        cr.clip();
        match design {
            Some(design) => draw_design(cr, design, x, y, width, height),
            None => {
                let label = if self.options().fields.extension && !item.extension().is_empty() {
                    item.extension()
                } else {
                    "MATRIZ".into()
                };
                draw_placeholder(cr, &label, x, y, width, height, style.muted_color)?;
            }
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
    preview: bool,
    elements: bool,
}

struct PageContext<'a> {
    cr: &'a Context,
    style: &'a Style,
    page: usize,
    entries: &'a [(usize, bool)],
    focus: FocusState<'a>,
}

#[derive(Clone, Copy)]
struct CardStyle<'a> {
    theme: &'a Style,
    included: bool,
    selected: bool,
    anchor: bool,
    preview: bool,
}

struct GridMetrics {
    columns: usize,
    per_page: usize,
    card_width: f64,
    card_height: f64,
    preview_height: f64,
    title_size: f64,
    detail_size: f64,
    detail_lines: usize,
}

fn grid_metrics(
    columns: usize,
    card_size: CardSize,
    detail_lines: usize,
    title_size: f64,
    detail_size: f64,
) -> GridMetrics {
    let columns = columns.clamp(1, 6);
    let detail_lines = detail_lines.max(1);
    let pad = 8.;
    let card_width =
        (f64::from(WIDTH) - 2. * PAGE_MARGIN - GRID_GAP * (columns as f64 - 1.)) / columns as f64;
    let preview_width = (card_width - 2. * pad).max(8.);
    let factor = match card_size {
        CardSize::Compact => 0.64,
        CardSize::Standard => 1.0,
        CardSize::Large => 1.28,
    };
    let preview_height = (preview_width * factor).max(8.);
    let title_size = title_size.clamp(6., 24.);
    let detail_size = detail_size.clamp(5., 18.);
    let span = 1.35 + (detail_lines - 1) as f64 * 1.25 + 0.35;
    let text_height = title_size + detail_size * span;
    let card_height = pad + preview_height + 9. + text_height + pad;
    let available = CONTENT_BOTTOM - CONTENT_TOP;
    let rows = (((available + GRID_GAP) / (card_height + GRID_GAP)).floor() as usize).max(1);
    GridMetrics {
        columns,
        per_page: columns * rows,
        card_width,
        card_height,
        preview_height,
        title_size,
        detail_size,
        detail_lines,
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

fn page_count_for(
    items: usize,
    layout: Layout,
    detail_lines: usize,
    title_size: f64,
    detail_size: f64,
) -> usize {
    if items == 0 {
        return 0;
    }
    match layout {
        Layout::Single => items,
        Layout::List => items.div_ceil(list_metrics().rows),
        Layout::Grid { columns, card_size } => items.div_ceil(
            grid_metrics(columns, card_size, detail_lines, title_size, detail_size).per_page,
        ),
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

fn format_measure(value: u16, options: CatalogOptions) -> String {
    let value = f64::from(value) / options.unit.divisor();
    let suffix = options.unit.suffix();
    if options.round_size {
        format!("{value:.0} {suffix}")
    } else {
        format!("{value:.1} {suffix}")
    }
}

fn format_dimensions(width: u16, height: u16, options: CatalogOptions) -> String {
    let divisor = options.unit.divisor();
    let width = f64::from(width) / divisor;
    let height = f64::from(height) / divisor;
    let suffix = options.unit.suffix();
    if options.round_size {
        format!("{width:.0} × {height:.0} {suffix}")
    } else {
        format!("{width:.1} × {height:.1} {suffix}")
    }
}

fn render_template_with(template: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut raw = String::new();
    let mut characters = template.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '{' if characters.peek() == Some(&'{') => {
                characters.next();
                raw.push('{');
            }
            '}' if characters.peek() == Some(&'}') => {
                characters.next();
                raw.push('}');
            }
            '{' => {
                let mut name = String::new();
                let mut closed = false;
                for next in characters.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    name.push(next);
                }
                if closed {
                    let key = name.trim().to_ascii_lowercase();
                    if let Some(value) = lookup(&key)
                        && !value.is_empty()
                    {
                        raw.push_str(&value);
                    }
                } else {
                    raw.push('{');
                    raw.push_str(&name);
                }
            }
            '}' => raw.push('}'),
            other => raw.push(other),
        }
    }
    let mut normalized = String::new();
    let mut previous_space = false;
    for character in raw.chars() {
        if character.is_whitespace() {
            if !previous_space && !normalized.is_empty() {
                normalized.push(' ');
                previous_space = true;
            }
        } else {
            normalized.push(character);
            previous_space = false;
        }
    }
    while normalized.ends_with(' ') {
        normalized.pop();
    }
    normalized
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

fn star_path(cr: &Context, points: usize, outer: f64, inner: f64) {
    for index in 0..points * 2 {
        let angle = -PI / 2. + index as f64 * PI / points as f64;
        let radius = if index % 2 == 0 { outer } else { inner };
        let x = angle.cos() * radius;
        let y = angle.sin() * radius;
        if index == 0 {
            cr.move_to(x, y);
        } else {
            cr.line_to(x, y);
        }
    }
    cr.close_path();
}

fn draw_element(cr: &Context, element: &DecorElement) -> Result<()> {
    let half = element.size.max(4.) / 2.;
    cr.save()?;
    cr.translate(element.x, element.y);
    cr.rotate(element.rotation.to_radians());
    set_color(cr, element.color, element.opacity.clamp(0., 1.));
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match element.kind {
        DecorKind::Star => {
            star_path(cr, 5, half, half * 0.45);
            cr.fill()?;
        }
        DecorKind::Sparkle => {
            let inner = half * 0.22;
            cr.move_to(0., -half);
            cr.line_to(inner, -inner);
            cr.line_to(half, 0.);
            cr.line_to(inner, inner);
            cr.line_to(0., half);
            cr.line_to(-inner, inner);
            cr.line_to(-half, 0.);
            cr.line_to(-inner, -inner);
            cr.close_path();
            cr.fill()?;
        }
        DecorKind::Snowflake => {
            cr.set_line_width((half * 0.15).clamp(1., 3.));
            for index in 0..6 {
                let angle = index as f64 * PI / 3.;
                let (dx, dy) = (angle.cos(), angle.sin());
                cr.move_to(0., 0.);
                cr.line_to(dx * half, dy * half);
                let branch_x = dx * half * 0.62;
                let branch_y = dy * half * 0.62;
                for delta in [-PI / 4., PI / 4.] {
                    let branch = angle + delta;
                    cr.move_to(branch_x, branch_y);
                    cr.line_to(
                        branch_x + branch.cos() * half * 0.28,
                        branch_y + branch.sin() * half * 0.28,
                    );
                }
            }
            cr.stroke()?;
        }
        DecorKind::Flower => {
            for index in 0..5 {
                let angle = index as f64 * 2. * PI / 5.;
                cr.arc(
                    angle.cos() * half * 0.44,
                    angle.sin() * half * 0.44,
                    half * 0.28,
                    0.,
                    2. * PI,
                );
                cr.fill()?;
            }
            cr.arc(0., 0., half * 0.2, 0., 2. * PI);
            cr.fill()?;
        }
        DecorKind::Heart => {
            cr.move_to(0., half * 0.78);
            cr.curve_to(
                -half * 1.15,
                half * 0.05,
                -half * 0.62,
                -half * 0.92,
                0.,
                -half * 0.28,
            );
            cr.curve_to(
                half * 0.62,
                -half * 0.92,
                half * 1.15,
                half * 0.05,
                0.,
                half * 0.78,
            );
            cr.close_path();
            cr.fill()?;
        }
        DecorKind::Leaf => {
            cr.move_to(0., -half);
            cr.curve_to(
                half * 0.95,
                -half * 0.35,
                half * 0.72,
                half * 0.58,
                0.,
                half,
            );
            cr.curve_to(
                -half * 0.72,
                half * 0.58,
                -half * 0.95,
                -half * 0.35,
                0.,
                -half,
            );
            cr.close_path();
            cr.fill()?;
        }
        DecorKind::Circle => {
            cr.set_line_width((half * 0.18).clamp(1., 4.));
            cr.arc(0., 0., half * 0.78, 0., 2. * PI);
            cr.stroke()?;
        }
        DecorKind::Ribbon => {
            for direction in [-1., 1.] {
                cr.move_to(direction * half * 0.1, 0.);
                cr.line_to(direction * half, -half * 0.66);
                cr.line_to(direction * half, half * 0.66);
                cr.close_path();
                cr.fill()?;
                cr.move_to(direction * half * 0.06, half * 0.08);
                cr.line_to(direction * half * 0.72, half * 0.98);
                cr.line_to(direction * half * 0.30, half * 0.98);
                cr.close_path();
                cr.fill()?;
            }
            cr.arc(0., 0., half * 0.24, 0., 2. * PI);
            cr.fill()?;
        }
        DecorKind::Gift => {
            let width = half * 1.5;
            let height = half * 1.25;
            let left = -width / 2.;
            let top = -height / 2. + half * 0.15;
            cr.set_line_width((half * 0.14).clamp(1., 4.));
            cr.rectangle(left, top, width, height);
            cr.stroke()?;
            cr.move_to(0., top);
            cr.line_to(0., top + height);
            cr.move_to(left, top + height * 0.42);
            cr.line_to(left + width, top + height * 0.42);
            cr.stroke()?;
            for direction in [-1., 1.] {
                cr.new_sub_path();
                cr.arc(
                    direction * half * 0.28,
                    top - half * 0.1,
                    half * 0.3,
                    0.,
                    2. * PI,
                );
            }
            cr.stroke()?;
        }
        DecorKind::Tree => {
            cr.move_to(0., -half);
            cr.line_to(half * 0.72, -half * 0.1);
            cr.line_to(half * 0.38, -half * 0.1);
            cr.line_to(half * 0.94, half * 0.55);
            cr.line_to(half * 0.18, half * 0.55);
            cr.line_to(half * 0.18, half * 0.95);
            cr.line_to(-half * 0.18, half * 0.95);
            cr.line_to(-half * 0.18, half * 0.55);
            cr.line_to(-half * 0.94, half * 0.55);
            cr.line_to(-half * 0.38, -half * 0.1);
            cr.line_to(-half * 0.72, -half * 0.1);
            cr.close_path();
            cr.fill()?;
        }
        DecorKind::Moon => {
            cr.arc(0., 0., half, 0.55, 2. * PI - 0.55);
            cr.arc_negative(half * 0.28, 0., half * 0.86, 2. * PI - 0.55, 0.55);
            cr.close_path();
            cr.fill()?;
        }
        DecorKind::Corner => {
            cr.set_line_width((half * 0.16).clamp(1.2, 4.));
            cr.move_to(-half, -half);
            cr.line_to(half, -half);
            cr.move_to(-half, -half);
            cr.line_to(-half, half);
            cr.stroke()?;
            cr.arc(-half, -half, half * 0.15, 0., 2. * PI);
            cr.fill()?;
        }
    }
    cr.restore()?;
    Ok(())
}

fn draw_excluded_overlay(
    cr: &Context,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    text: &str,
    background: u32,
) -> Result<()> {
    set_color(cr, background, 0.74);
    rounded_rectangle(cr, x, y, width, height, 8.);
    cr.fill()?;
    let font_size = (height * 0.085).clamp(7.5, 15.);
    select_font(cr, "Sans", font_size, true);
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

fn set_color(cr: &Context, color: u32, alpha: f64) {
    cr.set_source_rgba(
        f64::from((color >> 16) & 255) / 255.,
        f64::from((color >> 8) & 255) / 255.,
        f64::from(color & 255) / 255.,
        alpha,
    );
}

fn detail_color(style: &Style, kind: DetailKind) -> u32 {
    match kind {
        DetailKind::Dimensions => style.detail_dimensions_color,
        DetailKind::Colors => style.detail_colors_color,
        DetailKind::Stitches => style.detail_stitches_color,
        DetailKind::Time => style.detail_time_color,
        DetailKind::Value => style.detail_value_color,
        DetailKind::Extension => style.detail_extension_color,
        DetailKind::Auxiliary => style.card_detail_color,
    }
}

fn detail_size(style: &Style, kind: DetailKind) -> f64 {
    match kind {
        DetailKind::Dimensions => style.detail_dimensions_size,
        DetailKind::Colors => style.detail_colors_size,
        DetailKind::Stitches => style.detail_stitches_size,
        DetailKind::Time => style.detail_time_size,
        DetailKind::Value => style.detail_value_size,
        DetailKind::Extension => style.detail_extension_size,
        DetailKind::Auxiliary => style.card_detail_size,
    }
}

struct TitlePlacement<'a> {
    x: f64,
    y: f64,
    max_width: f64,
    family: &'a str,
    size: f64,
    color: u32,
    extension_color: u32,
    extension_size: f64,
}

#[derive(Clone, Copy)]
struct DetailTextStyle<'a> {
    style: &'a Style,
    family: &'a str,
    offset: f64,
    min_size: f64,
    max_size: f64,
}

fn draw_detail_segments(
    cr: &Context,
    text_style: DetailTextStyle<'_>,
    segments: &[(DetailKind, &str)],
    x: f64,
    y: f64,
    max_width: f64,
) -> Result<()> {
    let DetailTextStyle {
        style,
        family,
        offset,
        min_size,
        max_size,
    } = text_style;
    let mut cursor = x;
    for (index, (kind, text)) in segments.iter().enumerate() {
        let remaining = max_width - (cursor - x);
        if remaining <= 0. {
            break;
        }
        let size = (detail_size(style, *kind) + offset).clamp(min_size, max_size);
        select_font(cr, family, size, *kind == DetailKind::Value);
        set_color(cr, detail_color(style, *kind), 1.);
        let prefix = if index == 0 { "" } else { " · " };
        let rendered = fit_text(cr, &sanitize(&format!("{prefix}{text}")), remaining);
        if rendered.is_empty() {
            break;
        }
        cr.move_to(cursor, y);
        cr.show_text(&rendered)?;
        cursor += cr.text_extents(&rendered)?.x_advance();
        if rendered.ends_with('…') {
            break;
        }
    }
    Ok(())
}

fn select_font(cr: &Context, family: &str, size: f64, bold: bool) {
    cr.select_font_face(
        family,
        cairo::FontSlant::Normal,
        if bold {
            cairo::FontWeight::Bold
        } else {
            cairo::FontWeight::Normal
        },
    );
    cr.set_font_size(size);
}

fn image_surface(image: &ImageAsset) -> Result<ImageSurface> {
    let width = image.width as i32;
    let height = image.height as i32;
    let length = image.width as usize * image.height as usize * 4;
    if width <= 0 || height <= 0 || image.rgba.len() < length {
        return Err("Imagem de fundo inválida.".into());
    }
    let mut data = Vec::with_capacity(length);
    for pixel in image.rgba[..length].as_chunks::<4>().0 {
        let alpha = u16::from(pixel[3]);
        data.push(((u16::from(pixel[2]) * alpha + 127) / 255) as u8);
        data.push(((u16::from(pixel[1]) * alpha + 127) / 255) as u8);
        data.push(((u16::from(pixel[0]) * alpha + 127) / 255) as u8);
        data.push(pixel[3]);
    }
    ImageSurface::create_for_data(data, Format::ARgb32, width, height, width * 4)
        .map_err(Into::into)
}

pub(crate) fn load_svg_image(path: &Path) -> std::result::Result<ImageAsset, String> {
    let data = std::fs::read(path).map_err(|error| error.to_string())?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .map_err(|error| error.to_string())?;
    let size = tree.size();
    if size.width() <= 0. || size.height() <= 0. {
        return Err("SVG vazio.".into());
    }
    let scale = (512. / size.width().max(size.height())).min(1.);
    let width = (size.width() * scale).round().max(1.) as u32;
    let height = (size.height() * scale).round().max(1.) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "Não foi possível renderizar o SVG.".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = pixmap.take();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    Ok(ImageAsset {
        width,
        height,
        rgba: Arc::new(rgba),
    })
}

fn paint_image_cover(
    cr: &Context,
    image: &ImageAsset,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
) -> Result<()> {
    paint_image_fit(
        cr,
        image,
        ImageFit {
            x,
            y,
            width,
            height,
            alpha: 1.,
            cover: true,
            radius,
        },
    )
}

#[derive(Clone, Copy)]
struct ImageFit {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    alpha: f64,
    cover: bool,
    radius: f64,
}

fn paint_image_fit(cr: &Context, image: &ImageAsset, fit: ImageFit) -> Result<()> {
    let ImageFit {
        x,
        y,
        width,
        height,
        alpha,
        cover,
        radius,
    } = fit;
    let surface = image_surface(image)?;
    let image_width = f64::from(surface.width());
    let image_height = f64::from(surface.height());
    let scale = if cover {
        (width / image_width).max(height / image_height)
    } else {
        (width / image_width).min(height / image_height)
    };
    let drawn_width = image_width * scale;
    let drawn_height = image_height * scale;
    cr.save()?;
    if radius > 0. {
        rounded_rectangle(cr, x, y, width, height, radius);
    } else {
        cr.rectangle(x, y, width, height);
    }
    cr.clip();
    cr.translate(
        x + (width - drawn_width) / 2.,
        y + (height - drawn_height) / 2.,
    );
    cr.scale(scale, scale);
    cr.set_source_surface(&surface, 0., 0.)?;
    cr.paint_with_alpha(alpha.clamp(0., 1.))?;
    cr.restore()?;
    Ok(())
}

fn paint_card(
    cr: &Context,
    style: &Style,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
) -> Result<()> {
    set_color(cr, style.card_background, 1.);
    rounded_rectangle(cr, x, y, width, height, radius);
    cr.fill()?;
    if let Some(image) = style.card_image.as_deref() {
        paint_image_cover(cr, image, x, y, width, height, radius)?;
    }
    set_color(cr, style.muted_color, 0.30);
    cr.set_line_width(0.7);
    rounded_rectangle(cr, x, y, width, height, radius);
    cr.stroke()?;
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
    label: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    color: u32,
) -> Result<()> {
    set_color(cr, color, 1.);
    select_font(cr, "Sans", (height * 0.16).clamp(9., 30.), true);
    let extents = cr.text_extents(label)?;
    cr.move_to(
        x + (width - extents.x_advance()) / 2.,
        y + (height + extents.height()) / 2.,
    );
    cr.show_text(label)?;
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
    let pages = document.page_count_for(total, layout);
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
                            preview: false,
                            elements: true,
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
                            preview: false,
                            elements: true,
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

    fn write_design_steps(folder: &Path, name: &str, steps: usize) -> PathBuf {
        let mut builder = Builder::new(0x112233, DecodeMode::Simulation);
        for step in 0..steps {
            let dx = if step % 2 == 0 { 40 } else { -40 };
            let dy = if step % 3 == 0 { 10 } else { 0 };
            builder.push(Command::Stitch, dx, dy, 0).unwrap();
        }
        let design = builder.finish(0).unwrap();
        let path = folder.join(name);
        fs::write(&path, crate::pes_writer::encode(&design).unwrap()).unwrap();
        path
    }

    #[test]
    fn catalog_exports_paginated_pdf_and_image_sets() {
        let source = tempfile::tempdir().unwrap();
        let entries = entries(source.path(), 11);
        let document = Document::new("Coleção de teste", entries).unwrap();
        assert_eq!(document.len(), 11);
        assert_eq!(document.page_count(Layout::Single), 11);
        let grid = Layout::Grid {
            columns: 3,
            card_size: CardSize::Standard,
        };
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
        let grid_two = Layout::Grid {
            columns: 2,
            card_size: CardSize::Standard,
        };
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
                Layout::Grid {
                    columns: 2,
                    card_size: CardSize::Standard,
                },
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

    #[test]
    fn client_and_internal_modes_show_different_technical_detail() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Modos", entries(source.path(), 3)).unwrap();
        let item = &document.items[0];
        let client = document.item_lines(item).join(" | ");
        assert!(!client.contains("pontos"));
        assert!(!client.contains("Tempo"));
        let mut styled = Style {
            mode: CatalogMode::Internal,
            page_background: 0xf0f0ff,
            card_background: 0xffffff,
            accent_color: 0x224488,
            ..Style::default()
        };
        styled.elements.push(DecorElement::new(
            DecorKind::Star,
            40.,
            40.,
            24.,
            0x224488,
            0.8,
            false,
        ));
        document.set_style(styled);
        let internal = document.item_lines(item).join(" | ");
        assert!(internal.contains("pontos"));
        assert!(internal.contains("Tempo est."));
        let (_colored, details) = document.list_lines(item);
        assert!(details.contains("Tempo est."));
        let pages_source = tempfile::tempdir().unwrap();
        let client_preview = Document::new("Cliente", entries(pages_source.path(), 20)).unwrap();
        let compact = Layout::Grid {
            columns: 4,
            card_size: CardSize::Compact,
        };
        let standard = Layout::Grid {
            columns: 4,
            card_size: CardSize::Standard,
        };
        let large = Layout::Grid {
            columns: 4,
            card_size: CardSize::Large,
        };
        assert!(client_preview.page_count(compact) <= client_preview.page_count(standard));
        assert!(client_preview.page_count(standard) <= client_preview.page_count(large));
        assert!(client_preview.page_count(compact) < client_preview.page_count(standard));
    }

    #[test]
    fn base_preview_is_cached_until_style_or_title_changes() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Cache", entries(source.path(), 3)).unwrap();
        let layout = Layout::Grid {
            columns: 2,
            card_size: CardSize::Standard,
        };
        let first = document.preview_base(layout, 0).unwrap();
        let generation = document.preview_generation();
        let second = document.preview_base(layout, 0).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(generation, document.preview_generation());
        assert_ne!(
            first.as_ref(),
            &document.preview_state(layout, 0, &[0], Some(0)).unwrap()
        );
        document.set_title("Outro");
        assert_ne!(generation, document.preview_generation());
        let third = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&first, &third));
        document.set_style(Preset::Christmas.style(CatalogMode::Internal));
        let fourth = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&third, &fourth));
    }

    #[test]
    fn presets_change_catalog_render_and_export() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Estúdio", entries(source.path(), 2)).unwrap();
        let layout = Layout::Single;
        let out = tempfile::tempdir().unwrap();
        let before = export(
            &document,
            out.path(),
            "antes",
            OutputFormat::Pdf,
            layout,
            |_, _| true,
        )
        .unwrap();
        let base_before = document.preview_base(layout, 0).unwrap();
        let generation = document.preview_generation();
        assert!(document.set_style(Preset::NewYear.style(CatalogMode::Client)));
        assert_ne!(generation, document.preview_generation());
        let base_after = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&base_before, &base_after));
        let after = export(
            &document,
            out.path(),
            "depois",
            OutputFormat::Pdf,
            layout,
            |_, _| true,
        )
        .unwrap();
        assert_ne!(fs::read(&before).unwrap(), fs::read(&after).unwrap());
        assert_eq!(Preset::ALL.len(), 12);
        for preset in Preset::ALL {
            let styled = preset.style(CatalogMode::Client);
            if matches!(preset, Preset::Classic) {
                assert!(styled.elements.is_empty());
            } else {
                assert!(!styled.elements.is_empty(), "{}", preset.label());
            }
            assert!(styled.page_gradient.is_some(), "{}", preset.label());
        }
        let mut extra = document.style();
        extra.elements.push(DecorElement::new(
            DecorKind::Star,
            40.,
            40.,
            20.,
            0xd45a8a,
            0.8,
            false,
        ));
        assert!(document.set_style(extra));
    }

    #[test]
    fn price_options_round_clamp_and_average_values() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Preços", entries(source.path(), 3)).unwrap();
        let item = &document.items[0];
        let raw = item.stitches as f64;
        assert!(raw > 0.);
        document.set_price_per_thousand(Some(1000.));
        assert_eq!(document.item_value(item), Some(raw));

        document.set_round_price(true);
        assert_eq!(document.item_value(item), Some(raw.round()));
        document.set_price_range(Some(raw + 10.), None);
        assert_eq!(document.item_value(item), Some(raw + 10.));
        document.set_price_range(None, Some(raw + 20.));
        assert_eq!(document.item_value(item), Some(raw.round()));
        document.set_price_range(Some(500.), Some(100.));
        assert_eq!(document.options().min_price, Some(100.));
        assert_eq!(document.options().max_price, Some(500.));
        assert_eq!(document.item_value(item), Some(100.));
        document.set_round_price(false);
        assert_eq!(document.average_price(), Some(100.));
        document.set_show_average_price(true);
        let layout = Layout::Single;
        let with_average = document.preview_base(layout, 0).unwrap();
        document.set_show_average_price(false);
        let without_average = document.preview_base(layout, 0).unwrap();
        assert_ne!(with_average.as_ref(), without_average.as_ref());
    }

    #[test]
    fn automatic_per_thousand_price_derives_from_min_max_and_stitch_range() {
        let source = tempfile::tempdir().unwrap();
        let entries = [10usize, 20, 30]
            .into_iter()
            .map(|steps| {
                let path = write_design_steps(source.path(), &format!("passos-{steps}.pes"), steps);
                Entry::read(path)
            })
            .collect::<Vec<_>>();
        let document = Document::new("Automático", entries).unwrap();
        let stitches = document
            .items
            .iter()
            .map(|item| item.stitches)
            .collect::<Vec<_>>();
        let min_stitches = *stitches.iter().min().unwrap();
        let max_stitches = *stitches.iter().max().unwrap();
        assert!(max_stitches > min_stitches);
        document.set_price_range(Some(10.), Some(30.));
        document.set_auto_price_per_thousand(true);
        let expected_rate = 20. / ((max_stitches - min_stitches) as f64 / 1000.);
        assert_eq!(document.auto_price_per_thousand(), Some(expected_rate));
        assert_eq!(document.effective_price_per_thousand(), Some(expected_rate));
        for (item, &stitches) in document.items.iter().zip(&stitches) {
            let expected = 10.
                + 20. * (stitches as f64 - min_stitches as f64)
                    / (max_stitches - min_stitches) as f64;
            assert!((document.item_value(item).unwrap() - expected).abs() < 1e-9);
        }
        let lines = document.item_lines(&document.items[0]);
        assert!(lines.iter().any(|line| line.starts_with("Valor:")));
        assert!(
            document.detail_lines() >= lines.len(),
            "automatic prices must reserve the value line in grid cards"
        );
        document.set_included(2, false);
        let active_range = document
            .items
            .iter()
            .zip(document.included_flags())
            .filter(|(_, included)| *included)
            .map(|(item, _)| item.stitches)
            .collect::<Vec<_>>();
        let active_min = *active_range.iter().min().unwrap();
        let active_max = *active_range.iter().max().unwrap();
        assert_eq!(
            document.auto_price_per_thousand(),
            Some(20. / ((active_max - active_min) as f64 / 1000.))
        );
        document.set_auto_price_per_thousand(false);
        document.set_price_per_thousand(Some(50.));
        assert_eq!(
            document.effective_price_per_thousand(),
            Some(50.),
            "manual rate remains active when automatic mode is off"
        );
    }

    #[test]
    fn catalog_fields_units_and_size_rounding_change_rendered_details() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Características", entries(source.path(), 2)).unwrap();
        document.set_price_per_thousand(Some(100.));
        document.set_fields(CatalogFields {
            dimensions: false,
            colors: false,
            stitches: true,
            estimated_time: false,
            extension: true,
            value: true,
        });
        let lines = document.item_lines(&document.items[0]).join(" | ");
        assert!(!lines.contains("mm"));
        assert!(!lines.contains("cores"));
        assert!(lines.contains("pontos"));
        assert!(!lines.contains("Formato PES"));
        assert!(lines.contains("Valor:"));
        assert_eq!(document.display_title(&document.items[0]), "matriz-00.pes");
        document.set_fields(CatalogFields {
            extension: false,
            ..document.fields()
        });
        assert!(
            !document
                .item_lines(&document.items[0])
                .join(" | ")
                .contains("Formato PES")
        );
        assert_eq!(document.display_title(&document.items[0]), "matriz-00");
        document.set_fields(CatalogFields {
            extension: true,
            ..document.fields()
        });

        let unrounded_mm = format_dimensions(200, 350, CatalogOptions::default());
        assert_eq!(unrounded_mm, "20.0 × 35.0 mm");
        let rounded_mm = format_dimensions(
            200,
            350,
            CatalogOptions {
                round_size: true,
                ..CatalogOptions::default()
            },
        );
        assert_eq!(rounded_mm, "20 × 35 mm");
        let cm = CatalogOptions {
            unit: MeasureUnit::Centimeters,
            ..CatalogOptions::default()
        };
        assert_eq!(format_dimensions(200, 350, cm), "2.0 × 3.5 cm");
        assert_eq!(
            format_dimensions(
                200,
                350,
                CatalogOptions {
                    unit: MeasureUnit::Centimeters,
                    round_size: true,
                    ..CatalogOptions::default()
                }
            ),
            "2 × 4 cm"
        );
        document.set_fields(CatalogFields {
            dimensions: true,
            colors: false,
            stitches: true,
            estimated_time: false,
            extension: true,
            value: true,
        });
        document.set_unit(MeasureUnit::Centimeters);
        document.set_round_size(true);
        let cm_lines = document.item_lines(&document.items[0]).join(" | ");
        assert!(cm_lines.contains("cm"));
        assert!(!cm_lines.contains("mm"));

        document.set_fields(CatalogFields::defaults_for(CatalogMode::Client));
        let mut styled = document.style();
        styled.mode = CatalogMode::Internal;
        document.set_style(styled);
        assert_eq!(
            document.fields(),
            CatalogFields::defaults_for(CatalogMode::Internal)
        );
        document.set_fields(CatalogFields {
            dimensions: true,
            colors: false,
            stitches: true,
            estimated_time: false,
            extension: false,
            value: true,
        });
        let mut styled = document.style();
        styled.mode = CatalogMode::Client;
        document.set_style(styled);
        assert!(!document.fields().colors);
        assert!(document.fields().stitches);
    }

    #[test]
    fn label_templates_apply_tokens_after_pricing_and_fallback_safely() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Modelos", entries(source.path(), 2)).unwrap();
        document.set_price_per_thousand(Some(100.));
        let item = &document.items[0];
        let price = document.item_value_label(item).unwrap();
        document.set_template(
            TemplateField::Price,
            "{price} · {stitches} pontos · {dimensions}",
        );
        let lines = document.item_lines(item);
        let value_line = lines
            .iter()
            .find(|line| line.contains(&price))
            .expect("price template must apply after price calculation");
        assert!(value_line.contains(&format!("{} pontos", item.stitches)));
        assert!(value_line.contains("mm"));

        assert_eq!(
            document.preview_template("A {{literal}} {desconhecido} {colors}"),
            format!("A {{literal}} {}", item.colors)
        );
        assert_eq!(
            document.preview_template("Valor: {price}"),
            format!("Valor: {price}")
        );

        document.set_template(TemplateField::Colors, "");
        assert!(
            !document
                .item_lines(item)
                .iter()
                .any(|line| line.contains("cores"))
        );
        document.set_template(TemplateField::Dimensions, "{width} por {height}");
        let lines = document.item_lines(item);
        assert!(lines.iter().any(|line| line.contains("mm por")));
        document.set_template(TemplateField::CardDescription, "Sob encomenda · {stitches}");
        let lines = document.item_lines(item);
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("Sob encomenda · "))
        );
        document.set_template(TemplateField::CardDescription, "");
        assert!(
            !document
                .item_lines(item)
                .iter()
                .any(|line| line.starts_with("Sob encomenda"))
        );
        let mut fields = document.fields();
        fields.extension = true;
        document.set_fields(fields);
        document.set_template(TemplateField::Extension, "[{extension}]");
        assert_eq!(document.display_title(item), "matriz-00[pes]");
        let preview = document.preview_template("{unknown}{price}");
        assert_eq!(preview, price);
    }

    #[test]
    fn catalog_description_and_text_styles_customize_rendering() {
        let source = tempfile::tempdir().unwrap();
        let document = Document::new("Textos", entries(source.path(), 4)).unwrap();
        let layout = Layout::Grid {
            columns: 2,
            card_size: CardSize::Standard,
        };
        let base_pages = document.page_count(layout);
        let base = document.preview_base(layout, 0).unwrap();
        document.set_description("  Bordados personalizados  ");
        assert_eq!(document.description(), "Bordados personalizados");
        let with_description = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&base, &with_description));

        let mut style = document.style();
        style.header_title_size = 24.;
        style.header_title_color = 0xaa2233;
        style.header_description_size = 12.;
        style.header_description_color = 0x227744;
        style.card_title_size = 15.;
        style.card_title_color = 0x2244aa;
        style.card_detail_size = 11.;
        style.card_detail_color = 0x664422;
        style.detail_dimensions_color = 0x116688;
        style.detail_colors_color = 0x883311;
        style.detail_stitches_color = 0x336611;
        style.detail_time_color = 0x661188;
        style.detail_value_color = 0xaa2244;
        style.detail_extension_color = 0x2288aa;
        style.detail_dimensions_size = 10.;
        style.detail_colors_size = 10.;
        style.detail_stitches_size = 10.;
        style.detail_time_size = 10.;
        style.detail_value_size = 11.;
        style.detail_extension_size = 12.;
        assert!(document.set_style(style));
        let styled = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&with_description, &styled));
        assert!(document.page_count(layout) >= base_pages);

        let mut recolored = document.style();
        recolored.detail_value_color = 0x006600;
        assert!(document.set_style(recolored));
        let value_recolored = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&styled, &value_recolored));

        let mut resized = document.style();
        resized.detail_value_size = 14.;
        assert!(document.set_style(resized));
        let value_resized = document.preview_base(layout, 0).unwrap();
        assert!(!Arc::ptr_eq(&value_recolored, &value_resized));

        let preset = Preset::Pink.style(CatalogMode::Client);
        assert_eq!(preset.header_title_color, preset.text_color);
        assert_eq!(preset.header_description_color, preset.muted_color);
        assert_eq!(preset.card_title_color, preset.text_color);
        assert_eq!(preset.card_detail_color, preset.muted_color);
        assert_eq!(preset.detail_dimensions_color, preset.muted_color);
        assert_eq!(preset.detail_colors_color, preset.muted_color);
        assert_eq!(preset.detail_stitches_color, preset.muted_color);
        assert_eq!(preset.detail_time_color, preset.muted_color);
        assert_eq!(preset.detail_value_color, preset.muted_color);
        assert_eq!(preset.detail_extension_color, preset.text_color);
    }

    #[test]
    fn svg_images_load_with_transparency_and_aspect_ratio() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("star.svg");
        fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32"><rect width="64" height="32" fill="#ff0000" fill-opacity="0.5"/></svg>"##,
        )
        .unwrap();
        let asset = load_svg_image(&path).unwrap();
        assert_eq!((asset.width, asset.height), (64, 32));
        assert_eq!(asset.rgba.len(), 64 * 32 * 4);
        assert!(asset.rgba[3] > 0 && asset.rgba[3] < 255);
        assert!(asset.rgba[0] > 200);
    }
}
