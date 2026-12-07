// Janome JEF structure and palette data cross-checked with
// EmbroidePy/pyembroidery JefReader and EmbThreadJef (MIT).
use crate::{
    design_builder::Builder,
    pec::{Command, DecodeMode, Design},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PALETTE: [u32; 79] = [
    0x000000, 0x000000, 0xFFFFFF, 0xFFFF17, 0xFF6600, 0x2F5933, 0x237336, 0x65C2C8, 0xAB5A96,
    0xF669A0, 0xFF0000, 0xB1704E, 0x0B2F84, 0xE4C35D, 0x481A05, 0xAC9CC7, 0xFCF294, 0xF999B7,
    0xFAB381, 0xC9A480, 0x970533, 0xA0B8CC, 0x7FC21C, 0xE5E5E5, 0x889B9B, 0x98D6BD, 0xB2E1E3,
    0x368BA0, 0x4F83AB, 0x386A91, 0x071650, 0xF999A2, 0xF9676B, 0xE3311F, 0xE2A188, 0xB59474,
    0xE4CF99, 0xFFCB00, 0xE1ADD4, 0xC3007E, 0x80004B, 0x540571, 0xB10525, 0xCAE0C0, 0x899856,
    0x5C941A, 0x003114, 0x5DAE94, 0x4CBF8F, 0x007772, 0x595B61, 0xFFFFF2, 0xB15818, 0xCB8A07,
    0x986C80, 0x98692D, 0x4D3419, 0x4C330B, 0x33200A, 0x523A97, 0x0D217E, 0x1E77AC, 0xB2DD53,
    0xF33689, 0xDE649E, 0x984161, 0x4C5612, 0x4C881F, 0xE4DE79, 0xCB8A1A, 0xCBA21C, 0xFF9805,
    0xFCB257, 0xFFE505, 0xF0331F, 0x1A842D, 0x386CAE, 0xE3C4B4, 0xE3AC81,
];

fn integer(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        data.get(offset..offset + 4)
            .ok_or("Truncated JEF header")?
            .try_into()?,
    ))
}
fn delta(bytes: [u8; 2]) -> (i32, i32) {
    (i32::from(bytes[0] as i8), -i32::from(bytes[1] as i8))
}

pub(crate) fn decode(data: &[u8], mode: DecodeMode) -> Result<Design> {
    let offset = integer(data, 0)? as usize;
    let count = integer(data, 24)? as usize;
    if count == 0 || count > 65_536 {
        return Err("Invalid JEF color count".into());
    }
    // Header has a palette and a parallel table of thread types.
    let table_end = 116 + count * 8;
    if offset < table_end || offset > data.len() {
        return Err("Invalid JEF stitch offset".into());
    }
    let chart = data[116..116 + count * 4]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| i32::from_le_bytes(*b).unsigned_abs() as usize)
        .collect::<Vec<_>>();
    let mut colors = chart.into_iter();
    let first = colors
        .next()
        .filter(|i| *i != 0)
        .ok_or("Missing initial JEF thread")?;
    let mut builder = Builder::new(PALETTE[first % PALETTE.len()], mode);
    let mut stream = &data[offset..];
    while let Some((&[a, b], rest)) = stream.split_first_chunk::<2>() {
        stream = rest;
        if a != 0x80 {
            let (dx, dy) = delta([a, b]);
            builder.push(Command::Stitch, dx, dy, 0)?;
            continue;
        }
        if b == 0x10 {
            return builder.finish(0);
        }
        let (movement, rest) = stream
            .split_first_chunk::<2>()
            .ok_or("Truncated JEF control")?;
        stream = rest;
        let (dx, dy) = delta(*movement);
        match b {
            0x02 => builder.push(Command::Jump, dx, dy, 0)?,
            0x01 => {
                let index = colors.next().ok_or("Missing JEF color entry")?;
                // Color index zero is an operator stop, not a thread change.
                if index == 0 {
                    builder.push(Command::Stop, 0, 0, 0)?;
                } else {
                    builder.push(Command::ColorChange, 0, 0, PALETTE[index % PALETTE.len()])?;
                }
            }
            _ => return Err("Unsupported JEF control".into()),
        }
    }
    Err("Missing JEF end command".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(chart: &[i32], stream: &[u8]) -> Vec<u8> {
        let offset = 116 + chart.len() * 8;
        let mut data = vec![0; offset];
        data[..4].copy_from_slice(&(offset as u32).to_le_bytes());
        data[24..28].copy_from_slice(&(chart.len() as u32).to_le_bytes());
        for (i, c) in chart.iter().enumerate() {
            data[116 + i * 4..120 + i * 4].copy_from_slice(&c.to_le_bytes());
        }
        data.extend(stream);
        data
    }
    #[test]
    fn preserves_geometry_palette_stops_and_jumps() {
        let data = fixture(
            &[10, 0, 6],
            &[
                10, 20, 0x80, 2, 20, 0, 0x80, 1, 0, 0, 5, 0, 0x80, 1, 0, 0, 251, 246, 0x80, 0x10,
            ],
        );
        let d = decode(&data, DecodeMode::Simulation).unwrap();
        let metadata = decode(&data, DecodeMode::Metadata).unwrap();
        assert_eq!(metadata.metadata(), d.metadata());
        assert!(metadata.paths.is_empty() && metadata.sequence.is_empty());
        assert_eq!(
            (d.width, d.height, d.stitches, d.colors, d.jumps, d.trims),
            (35, 20, 3, 2, 1, 0)
        );
        assert_eq!(
            d.sequence
                .iter()
                .map(|s| (s.x, s.y, s.block, s.command))
                .collect::<Vec<_>>(),
            [
                (10, -20, 0, Command::Stitch),
                (30, -20, 0, Command::Jump),
                (30, -20, 0, Command::Stop),
                (35, -20, 0, Command::Stitch),
                (35, -20, 1, Command::ColorChange),
                (30, -10, 1, Command::Stitch)
            ]
        );
        assert!(d.svg().contains("#ff0000"));
        assert!(d.svg().contains("#237336"));
        assert!(
            decode(&data, DecodeMode::Preview)
                .unwrap()
                .sequence
                .is_empty()
        );
    }
    #[test]
    fn rejects_bad_offsets_and_truncated_controls() {
        assert!(decode(&[0; 100], DecodeMode::Preview).is_err());
        assert!(decode(&fixture(&[1], &[1, 2, 0x80, 2, 0]), DecodeMode::Preview).is_err());
        assert!(
            decode(
                &fixture(&[1], &[1, 2, 0x80, 1, 0, 0, 0x80, 0x10]),
                DecodeMode::Preview
            )
            .is_err()
        );
        assert!(
            decode(
                &fixture(&[1], &[1, 2, 0x80, 3, 0, 0, 0x80, 0x10]),
                DecodeMode::Preview
            )
            .is_err()
        );
    }
}
