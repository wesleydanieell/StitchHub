// Usable embroidery areas in tenths of a millimeter, width × height.
// Brother model-specific accessory catalogs (Brazil); see docs/development.md.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hoop {
    pub width: u32,
    pub height: u32,
}
impl Hoop {
    const fn mm(width: u32, height: u32) -> Self {
        Self {
            width: width * 10,
            height: height * 10,
        }
    }
}
pub const BP1530L: [Hoop; 6] = [
    Hoop::mm(60, 20),
    Hoop::mm(100, 100),
    Hoop::mm(100, 180),
    Hoop::mm(130, 180),
    Hoop::mm(150, 150),
    Hoop::mm(160, 260),
];
const BP2150L: [Hoop; 9] = [
    Hoop::mm(60, 20),
    Hoop::mm(100, 100),
    Hoop::mm(100, 180),
    Hoop::mm(130, 180),
    Hoop::mm(150, 150),
    Hoop::mm(160, 260),
    Hoop::mm(100, 300),
    Hoop::mm(180, 300),
    Hoop::mm(200, 300),
];
const BP3700: [Hoop; 12] = [
    Hoop::mm(60, 20),
    Hoop::mm(100, 100),
    Hoop::mm(100, 180),
    Hoop::mm(130, 180),
    Hoop::mm(150, 150),
    Hoop::mm(160, 260),
    Hoop::mm(100, 300),
    Hoop::mm(180, 300),
    Hoop::mm(200, 200),
    Hoop::mm(200, 300),
    Hoop::mm(240, 240),
    Hoop::mm(240, 360),
];
// Only model 56 and the exact area have been observed via network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Profile {
    Reference,
    Bp1430l,
    Bp1530l,
    Bp2150l,
    Bp3700,
    Unknown,
}
impl Profile {
    pub const MODELS: [Self; 4] = [Self::Bp1430l, Self::Bp1530l, Self::Bp2150l, Self::Bp3700];
    pub fn detected(model: u32, width: u32, height: u32) -> Self {
        match (model, width, height) {
            (56, 1600, 2600) => Self::Bp1530l,
            (0, 1600, 2600) => Self::Reference,
            _ => Self::Unknown,
        }
    }
    pub fn model(self) -> Self {
        if self == Self::Reference {
            Self::Bp1530l
        } else {
            self
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Reference => "Referência BP1530L (não verificada)",
            Self::Bp1430l => "Brother BP1430L",
            Self::Bp1530l => "Brother BP1530L",
            Self::Bp2150l => "Brother BP2150L",
            Self::Bp3700 => "Brother BP3700",
            Self::Unknown => "Modelo sem presets",
        }
    }
    pub fn hoops(self) -> &'static [Hoop] {
        match self.model() {
            Self::Bp1430l | Self::Bp1530l => &BP1530L,
            Self::Bp2150l => &BP2150L,
            Self::Bp3700 => &BP3700,
            _ => &[],
        }
    }
    pub fn maximum_ppm(self) -> Option<u32> {
        match self.model() {
            Self::Bp1430l | Self::Bp1530l => Some(850),
            Self::Bp2150l | Self::Bp3700 => Some(1050),
            _ => None,
        }
    }
    pub fn area(self) -> Option<Hoop> {
        self.hoops().last().copied()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fits,
    Rotated,
    TooLarge,
}

impl Hoop {
    pub fn name(self) -> String {
        format!(
            "{:.1} × {:.1} mm",
            f64::from(self.width) / 10.,
            f64::from(self.height) / 10.
        )
        .replace(".0", "")
    }
    pub fn fit(self, width: u32, height: u32) -> Fit {
        if width <= self.width && height <= self.height {
            Fit::Fits
        } else if height <= self.width && width <= self.height {
            Fit::Rotated
        } else {
            Fit::TooLarge
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_observed_model_and_area_enable_verified_profile() {
        assert_eq!(Profile::detected(56, 1600, 2600), Profile::Bp1530l);
        assert_eq!(Profile::detected(57, 1600, 2600), Profile::Unknown);
        assert_eq!(Profile::detected(56, 1000, 1000), Profile::Unknown);
        assert_eq!(Profile::detected(0, 1600, 2600), Profile::Reference);
        assert!(Profile::Unknown.hoops().is_empty());
    }
    #[test]
    fn checks_both_axes_and_rotation() {
        assert_eq!(BP1530L[1].fit(1000, 1000), Fit::Fits);
        assert_eq!(BP1530L[1].fit(1001, 999), Fit::TooLarge);
        assert_eq!(BP1530L[3].fit(1700, 1200), Fit::Rotated);
        assert_eq!(BP1530L[5].fit(2601, 100), Fit::TooLarge);
        assert_eq!(BP1530L[5].fit(1600, 2600), Fit::Fits);
    }
}
