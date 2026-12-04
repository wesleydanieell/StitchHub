// Estimates are planning values, not a measurement of machine performance.
// BP1530L reference maximum: 850 stitches/min (Brother product specification).
// https://www.brother.com.br/products/bp1530lbrdv
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Timing {
    pub ppm: u32,
    pub change_seconds: u32,
}

impl Timing {
    pub const REFERENCE: Self = Self {
        ppm: 600,
        change_seconds: 30,
    };

    pub fn estimate(self, stitches: usize, blocks: usize) -> u64 {
        let sewing = (stitches as u64)
            .saturating_mul(60)
            .div_ceil(u64::from(self.ppm.max(1)));
        sewing.saturating_add(
            (blocks.saturating_sub(1) as u64).saturating_mul(u64::from(self.change_seconds)),
        )
    }
}

pub fn duration(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    match minutes {
        0 => "0 min".into(),
        1..=59 => format!("{minutes} min"),
        _ => format!("{} h {:02} min", minutes / 60, minutes % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estimates_sewing_and_changes_without_charging_first_color() {
        let p = Timing::REFERENCE;
        assert_eq!(p.estimate(600, 1), 60);
        assert_eq!(p.estimate(600, 4), 150);
        assert_eq!(p.estimate(1, 0), 1);
        assert_eq!(p.estimate(0, 0), 0);
        assert_eq!(duration(3601), "1 h 01 min");
    }
}
