// Tajima DST uses balanced ternary movements in 0.1 mm units.
// Record layout cross-checked with EmbroidePy/pyembroidery DstReader (MIT).
use crate::pec::{Command, Design, Step};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn difference(byte: u8, positive: u8, negative: u8, weight: i32) -> i32 {
    (i32::from((byte >> positive) & 1) - i32::from((byte >> negative) & 1)) * weight
}
fn movement([a, b, c]: [u8; 3]) -> (i32, i32) {
    let x = difference(a, 0, 1, 1)
        + difference(b, 0, 1, 3)
        + difference(a, 2, 3, 9)
        + difference(b, 2, 3, 27)
        + difference(c, 2, 3, 81);
    let y = difference(a, 6, 7, 1)
        + difference(b, 6, 7, 3)
        + difference(a, 4, 5, 9)
        + difference(b, 4, 5, 27)
        + difference(c, 4, 5, 81);
    (x, y)
}

fn thread_chart(header: &[u8]) -> Vec<Option<u32>> {
    String::from_utf8_lossy(header)
        .split(['\r', '\n'])
        .filter_map(|line| {
            line.trim().strip_prefix("TC:").map(|value| {
                let hex = value.split(',').next()?.trim().trim_start_matches('#');
                if hex.len() != 6 {
                    return None;
                }
                u32::from_str_radix(hex, 16).ok()
            })
        })
        .collect()
}

const ILLUSTRATIVE: [u32; 8] = [
    0x2864ad, 0xc23d43, 0x258353, 0x9263bc, 0xd58a23, 0x238f9b, 0xb85d96, 0x60584e,
];

pub(crate) fn decode(data: &[u8], record: bool) -> Result<Design> {
    let header = data.get(..512).ok_or("Truncated DST header")?;
    if !header.starts_with(b"LA:") {
        return Err("Invalid DST header".into());
    }
    let chart = thread_chart(header);
    let rgb = |block: usize| {
        chart
            .get(block)
            .copied()
            .flatten()
            .unwrap_or(ILLUSTRATIVE[block % ILLUSTRATIVE.len()])
    };
    let mut design = Design {
        width: 0,
        height: 0,
        colors: 1,
        custom_colors: 0,
        stitches: 0,
        jumps: 0,
        trims: 0,
        paths: vec![],
        sequence: vec![],
    };
    let mut position = (0i32, 0i32);
    let (mut left, mut top, mut right, mut bottom) = (0, 0, 0, 0);
    let mut path = Vec::new();
    let mut ended = false;
    for (index, bytes) in data[512..].as_chunks::<3>().0.iter().enumerate() {
        if index >= 2_000_000 {
            return Err("Design exceeds DST command limit".into());
        }
        let bytes = *bytes;
        let c = bytes[2];
        if c & 3 != 3 {
            return Err("Invalid DST command marker".into());
        }
        if c & 0xf3 == 0xf3 {
            ended = true;
            break;
        }
        let command = match c & 0xc0 {
            0xc0 => Command::ColorChange,
            0x80 => Command::Jump,
            0x40 => return Err("DST sequin commands are not supported".into()),
            _ => Command::Stitch,
        };
        let (dx, dy) = movement(bytes);
        let next = (
            position.0.checked_add(dx).ok_or("Coordinate overflow")?,
            position.1.checked_add(dy).ok_or("Coordinate overflow")?,
        );
        let block = design.colors - 1;
        if command == Command::Stitch {
            if design.stitches >= 1_000_000 {
                return Err("Design exceeds stitch reader limit".into());
            }
            if path.is_empty() {
                path.push(position);
            }
            path.push(next);
            design.stitches += 1;
        } else {
            if !path.is_empty() {
                design.paths.push((rgb(block), std::mem::take(&mut path)));
            }
            if command == Command::ColorChange {
                design.colors += 1;
            } else {
                design.jumps += 1;
            }
        }
        position = next;
        left = left.min(next.0);
        right = right.max(next.0);
        top = top.min(next.1);
        bottom = bottom.max(next.1);
        if record {
            design.sequence.push(Step {
                x: next.0,
                y: next.1,
                color: rgb(design.colors - 1),
                block: design.colors - 1,
                command,
            });
        }
    }
    if !ended {
        return Err("Missing DST end command".into());
    }
    if design.stitches == 0 {
        return Err("DST contains no stitches".into());
    }
    if !path.is_empty() {
        design.paths.push((rgb(design.colors - 1), path));
    }
    design.width =
        u16::try_from(right.abs_diff(left)).map_err(|_| "DST width exceeds reader limit")?;
    design.height =
        u16::try_from(bottom.abs_diff(top)).map_err(|_| "DST height exceeds reader limit")?;
    design.custom_colors = chart
        .iter()
        .take(design.colors)
        .filter(|c| c.is_some())
        .count();
    Ok(design)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(commands: &[[u8; 3]], chart: &str) -> Vec<u8> {
        let mut header = format!("LA:Test\r{chart}").into_bytes();
        header.resize(512, b' ');
        header.extend(commands.iter().flatten().copied());
        header
    }
    #[test]
    fn movements_cover_all_balanced_ternary_weights() {
        assert_eq!(movement([0xa5, 0xa5, 0x27]), (121, -121));
        assert_eq!(movement([0x5a, 0x5a, 0x1b]), (-121, 121));
    }
    #[test]
    fn geometry_color_blocks_and_jump_preserve_order() {
        let data = fixture(
            &[
                [1, 0, 3],
                [0, 0, 0x87],
                [0, 0, 0xc3],
                [0x80, 0, 3],
                [0, 0, 0xf3],
            ],
            "TC:#123456,One,1\rTC:#abcdef,Two,2\r",
        );
        let d = decode(&data, true).unwrap();
        assert_eq!(
            (
                d.width,
                d.height,
                d.stitches,
                d.colors,
                d.jumps,
                d.trims,
                d.custom_colors
            ),
            (82, 1, 2, 2, 1, 0, 2)
        );
        assert_eq!(
            d.sequence
                .iter()
                .map(|s| (s.x, s.y, s.command))
                .collect::<Vec<_>>(),
            [
                (1, 0, Command::Stitch),
                (82, 0, Command::Jump),
                (82, 0, Command::ColorChange),
                (82, -1, Command::Stitch)
            ]
        );
        assert_eq!(d.paths[1].1, [(82, 0), (82, -1)]);
        assert!(d.svg().contains("#123456"));
        assert!(d.svg().contains("#abcdef"));
        assert!(decode(&data, false).unwrap().sequence.is_empty());
    }
    #[test]
    fn invalid_streams_fail_and_missing_colors_are_illustrative() {
        assert!(decode(&fixture(&[[1, 0, 3]], ""), false).is_err());
        assert!(decode(&fixture(&[[0, 0, 0x43], [0, 0, 0xf3]], ""), false).is_err());
        assert!(decode(&fixture(&[[0, 0, 0], [0, 0, 0xf3]], ""), false).is_err());
        let d = decode(
            &fixture(&[[1, 0, 3], [0, 0, 0xf3]], "TC:invalid,a,b\r"),
            false,
        )
        .unwrap();
        assert_eq!(d.custom_colors, 0);
        assert!(d.svg().contains("#2864ad"));
    }
}
