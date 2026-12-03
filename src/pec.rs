// PEC layout reference: EmbroidePy/pyembroidery PecReader.py.
// Thread RGB values are the standard PEC chart (approximate for custom PES threads).
use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_FILE: u64 = 32 * 1024 * 1024;
const PALETTE: [u32; 65] = [
    0x000000, 0x0e1f7c, 0x0a55a3, 0x008777, 0x4b6baf, 0xed171f, 0xd15c00, 0x913697, 0xe49acb,
    0x915fac, 0x9ed67d, 0xe8a900, 0xfeba35, 0xffff00, 0x70bc1f, 0xba9800, 0xa8a8a8, 0x7d6f00,
    0xffffb3, 0x4f5556, 0x000000, 0x0b3d91, 0x770176, 0x293133, 0x2a1301, 0xf64a8a, 0xb27824,
    0xfcbbc5, 0xfe370f, 0xf0f0f0, 0x6a1c8a, 0xa8ddc4, 0x2584bb, 0xfeb343, 0xfff36b, 0xd0a660,
    0xd15400, 0x66ba49, 0x134a46, 0x878787, 0xd8ccc6, 0x435607, 0xfdd9de, 0xf993bc, 0x003822,
    0xb2afd4, 0x686ab0, 0xefe3b9, 0xf73866, 0xb54b64, 0x132b1a, 0xc70156, 0xfe9e32, 0xa8deeb,
    0x00673e, 0x4e2990, 0x2f7e20, 0xffcccc, 0xffd911, 0x095ba6, 0xf0f970, 0xe3f35b, 0xff9900,
    0xfff08d, 0xffc8c8,
];

#[derive(Debug)]
pub struct Design {
    pub width: u16,
    pub height: u16,
    pub colors: usize,
    pub stitches: usize,
    pub jumps: usize,
    pub trims: usize,
    paths: Vec<(u32, Vec<(i32, i32)>)>,
}

impl Design {
    pub fn read(path: &Path) -> Result<Self> {
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_FILE + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_FILE {
            return Err("Design exceeds 32 MiB reader limit".into());
        }
        decode(&data)
    }

    pub fn svg(&self) -> String {
        let mut points = self.paths.iter().flat_map(|(_, p)| p.iter());
        let &(x, y) = points.next().unwrap_or(&(0, 0));
        let (mut left, mut top, mut right, mut bottom) = (x, y, x, y);
        for &(x, y) in points {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        let w = (f64::from(right) - f64::from(left)).max(1.0);
        let h = (f64::from(bottom) - f64::from(top)).max(1.0);
        let scale = (224.0 / w).min(224.0 / h);
        let ox = (256.0 - w * scale) / 2.0;
        let oy = (256.0 - h * scale) / 2.0;
        let mut svg = String::from(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"256\" height=\"256\" viewBox=\"0 0 256 256\"><rect width=\"256\" height=\"256\" rx=\"8\" fill=\"#f3f0e8\"/>",
        );
        for (color, path) in &self.paths {
            if path.len() < 2 {
                continue;
            }
            let _ = write!(
                svg,
                "<path fill=\"none\" stroke=\"#{color:06x}\" stroke-width=\"1.1\" stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\""
            );
            for (i, &(x, y)) in path.iter().enumerate() {
                let x = (f64::from(x) - f64::from(left)) * scale + ox;
                let y = (f64::from(y) - f64::from(top)) * scale + oy;
                let _ = write!(svg, "{}{x:.2} {y:.2}", if i == 0 { 'M' } else { 'L' });
            }
            svg.push_str("\"/>");
        }
        svg.push_str("</svg>");
        svg
    }
}

fn pec_block(data: &[u8]) -> Result<&[u8]> {
    let offset = if data.starts_with(b"#PEC0001") {
        8
    } else if data.starts_with(b"#PES")
        && data
            .get(4..8)
            .is_some_and(|v| v.iter().all(u8::is_ascii_digit))
    {
        u32::from_le_bytes(data.get(8..12).ok_or("Missing PEC offset")?.try_into()?) as usize
    } else {
        return Err("Unsupported PES/PEC signature".into());
    };
    if offset < 8 || data.starts_with(b"#PES") && offset < 12 {
        return Err("Invalid PEC offset".into());
    }
    data.get(offset..)
        .filter(|p| p.len() >= 528 && p.starts_with(b"LA:"))
        .ok_or_else(|| "Invalid PEC header".into())
}

pub(crate) fn dimensions(data: &[u8]) -> Result<(u16, u16)> {
    let p = pec_block(data)?;
    let w = u16::from_le_bytes(p[520..522].try_into()?);
    let h = u16::from_le_bytes(p[522..524].try_into()?);
    if w == 0 || h == 0 {
        return Err("Empty design dimensions".into());
    }
    Ok((w, h))
}

fn coordinate(data: &[u8], cursor: &mut usize) -> Result<(i32, u8)> {
    let first = *data.get(*cursor).ok_or("Truncated stitch coordinate")?;
    *cursor += 1;
    if first & 0x80 == 0 {
        return Ok((
            i32::from(first) - if first & 0x40 != 0 { 128 } else { 0 },
            0,
        ));
    }
    let second = *data.get(*cursor).ok_or("Truncated long coordinate")?;
    *cursor += 1;
    let raw = i32::from(u16::from_be_bytes([first & 15, second]));
    Ok((raw - if raw >= 2048 { 4096 } else { 0 }, first & 0x30))
}

pub(crate) fn preview_bytes(data: &[u8]) -> Option<String> {
    decode(data).ok().map(|d| d.svg())
}

fn decode(data: &[u8]) -> Result<Design> {
    let p = pec_block(data)?;
    let (width, height) = dimensions(data)?;
    let colors = if p[48] == 255 {
        0
    } else {
        usize::from(p[48]) + 1
    };
    let palette = &p[49..49 + colors];
    let block_len = u32::from_le_bytes([p[514], p[515], p[516], 0]) as usize;
    let end = 512usize
        .checked_add(block_len)
        .ok_or("Invalid stitch block length")?;
    let stream = p.get(528..end).ok_or("Truncated stitch block")?;
    let mut design = Design {
        width,
        height,
        colors,
        stitches: 0,
        jumps: 0,
        trims: 0,
        paths: Vec::new(),
    };
    let (mut x, mut y, mut cursor, mut color) = (0i32, 0i32, 0usize, 0usize);
    let mut path = Vec::new();
    let rgb = |i: usize| {
        palette
            .get(i)
            .map(|v| PALETTE[usize::from(*v) % PALETTE.len()])
            .unwrap_or(0x222222)
    };
    let mut ended = false;
    while cursor < stream.len() {
        let first = stream[cursor];
        if first == 0xff && (cursor + 1 == stream.len() || stream.get(cursor + 1) == Some(&0)) {
            ended = true;
            break;
        }
        if stream.get(cursor..cursor + 2) == Some(&[0xfe, 0xb0]) {
            if cursor + 3 > stream.len() {
                return Err("Truncated color change".into());
            }
            if !path.is_empty() {
                design.paths.push((rgb(color), std::mem::take(&mut path)));
            }
            color += 1;
            cursor += 3;
            continue;
        }
        let (dx, fx) = coordinate(stream, &mut cursor)?;
        let (dy, fy) = coordinate(stream, &mut cursor)?;
        let nx = x.checked_add(dx).ok_or("Coordinate overflow")?;
        let ny = y.checked_add(dy).ok_or("Coordinate overflow")?;
        let flags = fx | fy;
        if flags != 0 {
            if !path.is_empty() {
                design.paths.push((rgb(color), std::mem::take(&mut path)));
            }
            design.jumps += 1;
            if flags & 0x20 != 0 && flags & 0x10 == 0 {
                design.trims += 1;
            }
        } else {
            if design.stitches >= 1_000_000 {
                return Err("Design exceeds stitch reader limit".into());
            }
            if path.is_empty() {
                path.push((x, y));
            }
            path.push((nx, ny));
            design.stitches += 1;
        }
        x = nx;
        y = ny;
    }
    if !ended {
        return Err("Missing PEC end command".into());
    }
    if !path.is_empty() {
        design.paths.push((rgb(color), path));
    }
    Ok(design)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(stream: &[u8]) -> Vec<u8> {
        let mut data = b"#PEC0001".to_vec();
        let mut p = vec![0; 528];
        p[..3].copy_from_slice(b"LA:");
        p[48] = 1;
        p[49] = 5;
        p[50] = 3;
        p[520..522].copy_from_slice(&100u16.to_le_bytes());
        p[522..524].copy_from_slice(&200u16.to_le_bytes());
        p[514..517].copy_from_slice(&((16 + stream.len()) as u32).to_le_bytes()[..3]);
        data.extend(p);
        data.extend(stream);
        data
    }
    #[test]
    fn reads_stitches_and_does_not_draw_jumps() {
        let d = decode(&fixture(&[
            0x90, 10, 0, 10, 0, 0xfe, 0xb0, 1, 0xa0, 20, 0, 0x7f, 5, 0xff,
        ]))
        .unwrap();
        assert_eq!(
            (d.width, d.height, d.colors, d.stitches, d.jumps, d.trims),
            (100, 200, 2, 2, 2, 1)
        );
        assert_eq!(d.paths[0].1, [(10, 0), (20, 0)]);
        assert_eq!(d.paths[1].1, [(40, 0), (39, 5)]);
        assert!(d.svg().contains("#ed171f"));
        assert!(d.svg().contains("#008777"));
    }
    #[test]
    fn rejects_truncated_and_missing_end() {
        assert!(decode(&fixture(&[0x80])).is_err());
        assert!(decode(&fixture(&[1, 2])).is_err());
        assert!(decode(&fixture(&[0xff])[..530]).is_err());
    }
    #[test]
    fn pes_uses_embedded_offset() {
        let pec = fixture(&[1, 2, 0xff]);
        let mut pes = b"#PES0001".to_vec();
        pes.extend(12u32.to_le_bytes());
        pes.extend(&pec[8..]);
        assert_eq!(decode(&pes).unwrap().stitches, 1);
    }
}
