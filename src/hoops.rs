// The three standard frames supplied with the Brother BP1530L.
// Source: https://www.brother.com.br/products/bp1530lbrdv
// All dimensions are usable embroidery areas in tenths of a millimeter.
#[derive(Clone, Copy, Debug)]
pub struct Hoop {
    pub width: u32,
    pub height: u32,
}

pub const BP1530L: [Hoop; 3] = [
    Hoop {
        width: 1000,
        height: 1000,
    },
    Hoop {
        width: 1300,
        height: 1800,
    },
    Hoop {
        width: 1600,
        height: 2600,
    },
];

// Model 56 and this area were observed on the test BP1530L. Do not
// infer a different machine's frame compatibility from its area alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Reference,
    Bp1530l,
    Unknown,
}
impl Profile {
    pub fn detected(model: u32, width: u32, height: u32) -> Self {
        match (model, width, height) {
            (56, 1600, 2600) => Self::Bp1530l,
            (0, _, _) => Self::Reference,
            _ => Self::Unknown,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Reference => "Referência BP1530L (modelo não verificado)",
            Self::Bp1530l => "Brother BP1530L",
            Self::Unknown => "Modelo sem presets",
        }
    }
    pub fn hoops(self) -> &'static [Hoop] {
        match self {
            Self::Reference | Self::Bp1530l => &BP1530L,
            Self::Unknown => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Fits,
    Rotated,
    TooLarge,
}

impl Hoop {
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
        assert_eq!(BP1530L[0].fit(1000, 1000), Fit::Fits);
        assert_eq!(BP1530L[0].fit(1001, 999), Fit::TooLarge);
        assert_eq!(BP1530L[1].fit(1700, 1200), Fit::Rotated);
        assert_eq!(BP1530L[2].fit(2601, 100), Fit::TooLarge);
        assert_eq!(BP1530L[2].fit(1600, 2600), Fit::Fits);
    }
}
