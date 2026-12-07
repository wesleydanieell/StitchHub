// Melco EXP relative commands, in 0.1 mm units.
// Layout cross-checked with EmbroidePy/pyembroidery ExpReader (MIT).
use crate::{
    design_builder::Builder,
    pec::{Command, DecodeMode, Design},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn delta([x, y]: [u8; 2]) -> (i32, i32) {
    (i32::from(x as i8), -i32::from(y as i8))
}

pub(crate) fn decode(mut data: &[u8], mode: DecodeMode) -> Result<Design> {
    let mut builder = Builder::new(crate::design_builder::illustrative_color(0), mode);
    while !data.is_empty() {
        let (&[a, b], rest) = data
            .split_first_chunk::<2>()
            .ok_or("Truncated EXP stitch")?;
        data = rest;
        if a != 0x80 {
            let (dx, dy) = delta([a, b]);
            builder.push(Command::Stitch, dx, dy, 0)?;
            continue;
        }
        let (movement, rest) = data
            .split_first_chunk::<2>()
            .ok_or("Truncated EXP control")?;
        data = rest;
        let (dx, dy) = delta(*movement);
        match b {
            0x02 => builder.push(Command::Stitch, dx, dy, 0)?,
            0x04 => builder.push(Command::Jump, dx, dy, 0)?,
            // Trim payload is not a relative movement.
            0x80 => builder.push(Command::Trim, 0, 0, 0)?,
            // EXP encodes stops and thread changes identically.
            0x01 => {
                builder.push(
                    Command::ColorChange,
                    0,
                    0,
                    crate::design_builder::illustrative_color(builder.block() + 1),
                )?;
                if dx != 0 || dy != 0 {
                    builder.push(Command::Jump, dx, dy, 0)?;
                }
            }
            _ => return Err(format!("Unsupported EXP control 0x{b:02X}").into()),
        }
    }
    // Unlike PES/JEF/DST, EXP normally ends at EOF without a terminator.
    builder.finish(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_signed_geometry_and_explicit_trim() {
        let data = [
            10, 20, 0x80, 4, 30, 0, 0x80, 0x80, 7, 0, 0x80, 1, 5, 246, 251, 10, 0x80, 2, 1, 255,
        ];
        let d = decode(&data, DecodeMode::Simulation).unwrap();
        let metadata = decode(&data, DecodeMode::Metadata).unwrap();
        assert_eq!(metadata.metadata(), d.metadata());
        assert!(metadata.paths.is_empty() && metadata.sequence.is_empty());
        assert_eq!(
            (d.width, d.height, d.stitches, d.colors, d.jumps, d.trims),
            (45, 20, 3, 2, 2, 1)
        );
        assert_eq!(
            d.sequence
                .iter()
                .map(|s| (s.x, s.y, s.command))
                .collect::<Vec<_>>(),
            [
                (10, -20, Command::Stitch),
                (40, -20, Command::Jump),
                (40, -20, Command::Trim),
                (40, -20, Command::ColorChange),
                (45, -10, Command::Jump),
                (40, -20, Command::Stitch),
                (41, -19, Command::Stitch)
            ]
        );
        assert_eq!(d.paths[1].1, [(45, -10), (40, -20), (41, -19)]);
        assert_eq!(d.custom_colors, 0);
    }
    #[test]
    fn rejects_truncation_and_unknown_controls() {
        for data in [
            &[][..],
            &[1][..],
            &[1, 2, 0x80, 4, 1][..],
            &[1, 2, 0x80, 3, 0, 0][..],
        ] {
            assert!(decode(data, DecodeMode::Preview).is_err());
        }
        let d = decode(&[1, 2], DecodeMode::Preview).unwrap();
        assert!(d.sequence.is_empty());
        assert_eq!(d.stitches, 1);
    }
}
