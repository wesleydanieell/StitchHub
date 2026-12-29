// PEC layout reference: EmbroidePy/pyembroidery PecReader.py.
// PES custom RGB values take precedence; PEC chart is the fallback.
use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MAX_FILE: u64 = 32 * 1024 * 1024;
pub(crate) const PALETTE: [u32; 65] = [
    0x000000, 0x0e1f7c, 0x0a55a3, 0x008777, 0x4b6baf, 0xed171f, 0xd15c00, 0x913697, 0xe49acb,
    0x915fac, 0x9ed67d, 0xe8a900, 0xfeba35, 0xffff00, 0x70bc1f, 0xba9800, 0xa8a8a8, 0x7d6f00,
    0xffffb3, 0x4f5556, 0x000000, 0x0b3d91, 0x770176, 0x293133, 0x2a1301, 0xf64a8a, 0xb27824,
    0xfcbbc5, 0xfe370f, 0xf0f0f0, 0x6a1c8a, 0xa8ddc4, 0x2584bb, 0xfeb343, 0xfff36b, 0xd0a660,
    0xd15400, 0x66ba49, 0x134a46, 0x878787, 0xd8ccc6, 0x435607, 0xfdd9de, 0xf993bc, 0x003822,
    0xb2afd4, 0x686ab0, 0xefe3b9, 0xf73866, 0xb54b64, 0x132b1a, 0xc70156, 0xfe9e32, 0xa8deeb,
    0x00673e, 0x4e2990, 0x2f7e20, 0xffcccc, 0xffd911, 0x095ba6, 0xf0f970, 0xe3f35b, 0xff9900,
    0xfff08d, 0xffc8c8,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Stitch,
    Jump,
    Trim,
    ColorChange,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Step {
    pub x: i32,
    pub y: i32,
    pub color: u32,
    pub block: usize,
    pub command: Command,
}

#[derive(Clone, Copy)]
pub(crate) enum DecodeMode {
    Metadata,
    Preview,
    Simulation,
}

impl DecodeMode {
    pub(crate) fn geometry(self) -> bool {
        !matches!(self, Self::Metadata)
    }

    pub(crate) fn sequence(self) -> bool {
        matches!(self, Self::Simulation)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DesignMetadata {
    pub width: u16,
    pub height: u16,
    pub stitches: usize,
    pub colors: usize,
    pub jumps: usize,
    pub trims: usize,
}

pub(crate) struct PreviewLayout {
    pub width: f64,
    pub height: f64,
    left: i32,
    top: i32,
    scale: f64,
    ox: f64,
    oy: f64,
}

impl PreviewLayout {
    pub fn point(&self, x: i32, y: i32) -> (f64, f64) {
        (
            (f64::from(x) - f64::from(self.left)) * self.scale + self.ox,
            (f64::from(y) - f64::from(self.top)) * self.scale + self.oy,
        )
    }
}

#[derive(Debug)]
pub struct Design {
    pub width: u16,
    pub height: u16,
    pub colors: usize,
    pub custom_colors: usize,
    pub stitches: usize,
    pub jumps: usize,
    pub trims: usize,
    pub(crate) paths: Vec<(u32, Vec<(i32, i32)>)>,
    pub(crate) sequence: Vec<Step>,
}

impl Design {
    pub fn read(path: &Path) -> Result<Self> {
        Self::read_mode(path, DecodeMode::Preview)
    }
    pub(crate) fn read_simulation(path: &Path) -> Result<Self> {
        Self::read_mode(path, DecodeMode::Simulation)
    }
    pub(crate) fn read_metadata(path: &Path) -> Result<DesignMetadata> {
        Self::read_mode(path, DecodeMode::Metadata).map(|d| d.metadata())
    }
    pub(crate) fn metadata(&self) -> DesignMetadata {
        DesignMetadata {
            width: self.width,
            height: self.height,
            stitches: self.stitches,
            colors: self.colors,
            jumps: self.jumps,
            trims: self.trims,
        }
    }
    fn read_mode(path: &Path, mode: DecodeMode) -> Result<Self> {
        let data = Self::source_bytes(path)?;
        Self::decode_source(path, &data, mode)
    }

    pub(crate) fn source_bytes(path: &Path) -> Result<Vec<u8>> {
        // Pipes and devices are not embroidery documents and may block reads.
        if !std::fs::metadata(path)?.is_file() {
            return Err("Design source must be a regular file".into());
        }
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_FILE + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_FILE {
            return Err("Design exceeds 32 MiB reader limit".into());
        }
        Ok(data)
    }

    pub(crate) fn decode_source(path: &Path, data: &[u8], mode: DecodeMode) -> Result<Self> {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("dst") => crate::dst::decode(data, mode),
            Some("jef") => crate::jef::decode(data, mode),
            Some("exp") => crate::exp::decode(data, mode),
            Some("vp3") => crate::vp3::decode(data, mode),
            _ => decode_mode(data, mode),
        }
    }

    pub(crate) fn bounds(&self) -> (i32, i32, i32, i32) {
        let mut points = self.paths.iter().flat_map(|(_, p)| p.iter());
        let &(x, y) = points.next().unwrap_or(&(0, 0));
        let (mut left, mut top, mut right, mut bottom) = (x, y, x, y);
        for &(x, y) in points {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        (left, top, right, bottom)
    }

    pub fn checked_dimensions(&self) -> (u32, u32) {
        let (left, top, right, bottom) = self.bounds();
        (
            u32::from(self.width).max(right.abs_diff(left)),
            u32::from(self.height).max(bottom.abs_diff(top)),
        )
    }

    pub fn hoop_svg(&self, hoop: crate::hoops::Hoop, fit: crate::hoops::Fit) -> String {
        self.hoop_frame(hoop, fit, false)
    }

    pub(crate) fn hoop_preview_svg(
        &self,
        hoop: crate::hoops::Hoop,
        fit: crate::hoops::Fit,
    ) -> String {
        self.hoop_frame(hoop, fit, true)
    }

    fn hoop_frame(&self, hoop: crate::hoops::Hoop, fit: crate::hoops::Fit, tight: bool) -> String {
        use crate::hoops::Fit;
        let (left, top, right, bottom) = self.bounds();
        let (w, h) = self.checked_dimensions();
        // Preserve the original orientation; rotation is advice, not an edit.
        let overflows = fit != Fit::Fits;
        let scale =
            (216.0 / f64::from(w.max(hoop.width))).min(216.0 / f64::from(h.max(hoop.height)));
        let hw = f64::from(hoop.width) * scale;
        let hh = f64::from(hoop.height) * scale;
        let border = if overflows { "#c01c28" } else { "#26744e" };
        let (fw, fh) = if tight {
            (
                (f64::from(w.max(hoop.width)) * scale + 16.).ceil(),
                (f64::from(h.max(hoop.height)) * scale + 16.).ceil(),
            )
        } else {
            (256., 256.)
        };
        let hx = (fw - hw) / 2.;
        let hy = (fh - hh) / 2.;
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{fw}\" height=\"{fh}\" viewBox=\"0 0 {fw} {fh}\"><rect width=\"{fw}\" height=\"{fh}\" rx=\"8\" fill=\"#d2d0cb\"/><rect x=\"{hx:.2}\" y=\"{hy:.2}\" width=\"{hw:.2}\" height=\"{hh:.2}\" fill=\"#f3f0e8\"/>"
        );
        let cx = (f64::from(left) + f64::from(right)) / 2.;
        let cy = (f64::from(top) + f64::from(bottom)) / 2.;
        self.write_paths(&mut svg, |x, y| {
            let (x, y) = (f64::from(x) - cx, f64::from(y) - cy);
            (fw / 2. + x * scale, fh / 2. + y * scale)
        });
        // Draw the hoop boundary above the stitches so its actual limit
        // remains visible even when a design crosses it. The translucent
        // outer band is a visual cue, not additional usable area.
        let _ = write!(
            svg,
            "<rect x=\"{hx:.2}\" y=\"{hy:.2}\" width=\"{hw:.2}\" height=\"{hh:.2}\" fill=\"none\" stroke=\"{border}\" stroke-width=\"7\" opacity=\"0.20\"/><rect x=\"{hx:.2}\" y=\"{hy:.2}\" width=\"{hw:.2}\" height=\"{hh:.2}\" fill=\"none\" stroke=\"#ffffff\" stroke-width=\"3.5\"/><rect x=\"{hx:.2}\" y=\"{hy:.2}\" width=\"{hw:.2}\" height=\"{hh:.2}\" fill=\"none\" stroke=\"{border}\" stroke-width=\"2\" stroke-dasharray=\"6 2\"/>"
        );
        if overflows {
            let dw = f64::from(w) * scale;
            let dh = f64::from(h) * scale;
            let _ = write!(
                svg,
                "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{dw:.2}\" height=\"{dh:.2}\" fill=\"none\" stroke=\"#c01c28\" stroke-width=\"0.75\" opacity=\"0.8\"/>",
                (fw - dw) / 2.,
                (fh - dh) / 2.
            );
        }
        svg.push_str("</svg>");
        svg
    }

    pub fn svg(&self) -> String {
        self.design_frame(false)
    }

    pub(crate) fn preview_svg(&self) -> String {
        self.design_frame(true)
    }

    pub(crate) fn preview_layout(&self, tight: bool) -> PreviewLayout {
        let (left, top, right, bottom) = self.bounds();
        let w = (f64::from(right) - f64::from(left)).max(1.0);
        let h = (f64::from(bottom) - f64::from(top)).max(1.0);
        let scale = (224.0 / w).min(224.0 / h);
        let (fw, fh) = if tight {
            ((w * scale + 12.).ceil(), (h * scale + 12.).ceil())
        } else {
            (256., 256.)
        };
        PreviewLayout {
            width: fw,
            height: fh,
            left,
            top,
            scale,
            ox: (fw - w * scale) / 2.,
            oy: (fh - h * scale) / 2.,
        }
    }

    fn design_frame(&self, tight: bool) -> String {
        let layout = self.preview_layout(tight);
        let (fw, fh) = (layout.width, layout.height);
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{fw}\" height=\"{fh}\" viewBox=\"0 0 {fw} {fh}\"><rect width=\"{fw}\" height=\"{fh}\" rx=\"8\" fill=\"#f3f0e8\"/>"
        );
        self.write_paths(&mut svg, |x, y| layout.point(x, y));
        svg.push_str("</svg>");
        svg
    }
    fn write_paths(&self, svg: &mut String, transform: impl Fn(i32, i32) -> (f64, f64)) {
        for (color, path) in &self.paths {
            if path.len() < 2 {
                continue;
            }
            let _ = write!(
                svg,
                "<path fill=\"none\" stroke=\"#{color:06x}\" stroke-width=\"1.1\" stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\""
            );
            for (i, &(x, y)) in path.iter().enumerate() {
                let (x, y) = transform(x, y);
                let _ = write!(svg, "{}{x:.2} {y:.2}", if i == 0 { 'M' } else { 'L' });
            }
            svg.push_str("\"/>");
        }
    }
}

pub(crate) fn pec_block(data: &[u8]) -> Result<&[u8]> {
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

pub(crate) fn decode(data: &[u8]) -> Result<Design> {
    decode_mode(data, DecodeMode::Preview)
}
pub(crate) fn decode_simulation(data: &[u8]) -> Result<Design> {
    decode_mode(data, DecodeMode::Simulation)
}
fn decode_mode(data: &[u8], mode: DecodeMode) -> Result<Design> {
    let p = pec_block(data)?;
    let (width, height) = dimensions(data)?;
    let colors = if p[48] == 255 {
        0
    } else {
        usize::from(p[48]) + 1
    };
    if colors == 0 {
        return Err("PEC has no declared color blocks".into());
    }
    let (palette, custom_colors) = crate::pes_colors::map(
        &crate::pes_colors::chart(data).unwrap_or_default(),
        &p[49..49 + colors],
        &PALETTE,
    );
    let block_len = u32::from_le_bytes([p[514], p[515], p[516], 0]) as usize;
    let end = 512usize
        .checked_add(block_len)
        .ok_or("Invalid stitch block length")?;
    let stream = p.get(528..end).ok_or("Truncated stitch block")?;
    let mut design = Design {
        width,
        height,
        colors,
        custom_colors,
        stitches: 0,
        jumps: 0,
        trims: 0,
        paths: Vec::new(),
        sequence: Vec::new(),
    };
    let (mut x, mut y, mut cursor, mut color) = (0i32, 0i32, 0usize, 0usize);
    let mut path = Vec::new();
    let rgb = |i: usize| palette.get(i).copied().unwrap_or(0x222222);
    let mut ended = false;
    let mut commands = 0usize;
    let (mut left, mut top, mut right, mut bottom) = (0, 0, 0, 0);
    while cursor < stream.len() {
        let first = stream[cursor];
        if first == 0xff && (cursor + 1 == stream.len() || stream.get(cursor + 1) == Some(&0)) {
            ended = true;
            break;
        }
        commands += 1;
        if commands > 2_000_000 {
            return Err("Design exceeds command reader limit".into());
        }
        if stream.get(cursor..cursor + 2) == Some(&[0xfe, 0xb0]) {
            if cursor + 3 > stream.len() {
                return Err("Truncated color change".into());
            }
            if !path.is_empty() {
                design.paths.push((rgb(color), std::mem::take(&mut path)));
            }
            color += 1;
            if color >= colors {
                return Err("PEC color changes exceed declared color table".into());
            }
            if mode.sequence() {
                design.sequence.push(Step {
                    x,
                    y,
                    color: rgb(color),
                    block: color,
                    command: Command::ColorChange,
                });
            }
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
            if mode.geometry() {
                if path.is_empty() {
                    path.push((x, y));
                }
                path.push((nx, ny));
            }
            design.stitches += 1;
        }
        if mode.sequence() {
            let command = if flags == 0 {
                Command::Stitch
            } else if flags & 0x20 != 0 && flags & 0x10 == 0 {
                Command::Trim
            } else {
                Command::Jump
            };
            design.sequence.push(Step {
                x: nx,
                y: ny,
                color: rgb(color),
                block: color,
                command,
            });
        }
        x = nx;
        y = ny;
        left = left.min(x);
        top = top.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
        if right.abs_diff(left) > u32::from(u16::MAX) || bottom.abs_diff(top) > u32::from(u16::MAX)
        {
            return Err("PEC movement exceeds reader dimension limit".into());
        }
    }
    if !ended {
        return Err("Missing PEC end command".into());
    }
    if design.stitches == 0 {
        return Err("Design contains no stitches".into());
    }
    if !path.is_empty() {
        design.paths.push((rgb(color), path));
    }
    // Keep the declared area as a lower bound. Include initial, final and
    // intermediate non-sewing movements, not just rendered stitch paths.
    design.width = width.max(
        u16::try_from(right.abs_diff(left))
            .map_err(|_| "PEC movement width exceeds reader limit")?,
    );
    design.height = height.max(
        u16::try_from(bottom.abs_diff(top))
            .map_err(|_| "PEC movement height exceeds reader limit")?,
    );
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
    fn mutated_and_truncated_documents_do_not_panic() {
        let pec = fixture(&[1, 2, 0xfe, 0xb0, 1, 3, 4, 0xff]);
        let pes = custom_fixture(b"#PES0060", 36, 24, false);
        let mut dst = b"LA:Example".to_vec();
        dst.resize(512, b' ');
        dst.extend([1, 0, 3, 0, 0, 0xf3]);
        let mut jef = vec![0; 124];
        jef[..4].copy_from_slice(&124u32.to_le_bytes());
        jef[24..28].copy_from_slice(&1u32.to_le_bytes());
        jef[116..120].copy_from_slice(&10u32.to_le_bytes());
        jef.extend([1, 2, 0x80, 0x10]);
        let exp = vec![1, 2, 0x80, 4, 3, 4, 5, 6];
        let vp3 = crate::vp3::tests::fixture();
        type Reader = fn(&[u8], DecodeMode) -> Result<Design>;
        let readers: [(Vec<u8>, Reader); 6] = [
            (pec, decode_mode),
            (pes, decode_mode),
            (dst, crate::dst::decode),
            (jef, crate::jef::decode),
            (exp, crate::exp::decode),
            (vp3, crate::vp3::decode),
        ];
        for (data, decode) in readers {
            assert!(decode(&data, DecodeMode::Simulation).is_ok());
            for length in 0..data.len() {
                for mode in [
                    DecodeMode::Metadata,
                    DecodeMode::Preview,
                    DecodeMode::Simulation,
                ] {
                    let _ = decode(&data[..length], mode);
                }
            }
            for offset in 0..data.len() {
                for value in [0, 0x80, 0xff] {
                    let mut input = data.clone();
                    input[offset] = value;
                    for mode in [
                        DecodeMode::Metadata,
                        DecodeMode::Preview,
                        DecodeMode::Simulation,
                    ] {
                        if let Ok(design) = decode(&input, mode) {
                            assert!(design.stitches > 0);
                            assert!(design.stitches <= 1_000_000);
                            let _ = design.svg();
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rejects_non_regular_design_sources() {
        let directory = std::env::temp_dir();
        assert!(Design::read(&directory).is_err());
        #[cfg(unix)]
        assert!(Design::read(Path::new("/dev/zero")).is_err());
    }

    #[test]
    fn hoop_preview_preserves_scale_and_checks_real_stitch_bounds() {
        use crate::hoops::{BP1530L, Fit};
        let d = Design {
            width: 100,
            height: 100,
            colors: 1,
            custom_colors: 0,
            stitches: 1,
            jumps: 0,
            trims: 0,
            paths: vec![(0x123456, vec![(0, 0), (1700, 1200)])],
            sequence: vec![],
        };
        assert_eq!(d.checked_dimensions(), (1700, 1200));
        let small = BP1530L
            .iter()
            .copied()
            .find(|h| h.width == 1000 && h.height == 1000)
            .unwrap();
        let large = BP1530L
            .iter()
            .copied()
            .find(|h| h.width == 1300 && h.height == 1800)
            .unwrap();
        assert_eq!(small.fit(1700, 1200), Fit::TooLarge);
        let svg = d.hoop_svg(large, Fit::Rotated);
        assert!(svg.contains("#123456"));
        assert!(svg.contains("stroke-dasharray"));
        assert!(svg.contains("#c01c28")); // Original orientation still overflows.
        let fitting = Design {
            width: 100,
            height: 100,
            colors: 1,
            custom_colors: 0,
            stitches: 1,
            jumps: 0,
            trims: 0,
            paths: vec![(0x123456, vec![(0, 0), (800, 600)])],
            sequence: vec![],
        };
        let (w, h) = fitting.checked_dimensions();
        let svg = fitting.hoop_svg(small, small.fit(w, h));
        assert!(svg.contains("#26744e"));
        assert!(svg.contains("stroke-width=\"7\""));
        assert!(!svg.contains("#c01c28"));
        assert!(d.hoop_svg(small, Fit::TooLarge).contains("#c01c28"));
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
    fn simulation_preserves_commands_and_positions() {
        let data = fixture(&[
            0x90, 10, 0, 10, 0, 0xfe, 0xb0, 1, 0xa0, 20, 0, 0x7f, 5, 0xff,
        ]);
        assert!(decode(&data).unwrap().sequence.is_empty());
        let d = decode_simulation(&data).unwrap();
        let metadata = decode_mode(&data, DecodeMode::Metadata).unwrap();
        assert_eq!(metadata.metadata(), d.metadata());
        assert!(metadata.paths.is_empty() && metadata.sequence.is_empty());
        let commands = d
            .sequence
            .iter()
            .map(|s| (s.command, s.x, s.y, s.block))
            .collect::<Vec<_>>();
        assert_eq!(
            commands,
            [
                (Command::Jump, 10, 0, 0),
                (Command::Stitch, 20, 0, 0),
                (Command::ColorChange, 20, 0, 1),
                (Command::Trim, 40, 0, 1),
                (Command::Stitch, 39, 5, 1)
            ]
        );
        assert_eq!(d.sequence[1].color, 0xed171f);
        assert_eq!(d.sequence[4].color, 0x008777);
    }

    #[test]
    fn rejects_truncated_and_missing_end() {
        assert!(decode(&fixture(&[0x80])).is_err());
        assert!(decode(&fixture(&[1, 2])).is_err());
        assert!(decode(&fixture(&[0xff])[..530]).is_err());
    }
    #[test]
    fn rejects_empty_design_and_undeclared_color_changes() {
        assert!(decode(&fixture(&[0xff])).is_err());
        assert!(decode(&fixture(&[0x90, 10, 0, 0xff])).is_err());
        let excessive = fixture(&[1, 2, 0xfe, 0xb0, 2, 1, 2, 0xfe, 0xb0, 1, 1, 2, 0xff]);
        assert!(decode(&excessive).is_err());
        assert!(decode_simulation(&excessive).is_err());
        let mut no_colors = fixture(&[1, 2, 0xff]);
        no_colors[8 + 48] = 255;
        assert!(decode(&no_colors).is_err());
    }

    #[test]
    fn preview_and_simulation_share_the_command_budget() {
        let mut stream = vec![1, 2];
        stream.extend([0x90, 0, 0].repeat(2_000_000));
        stream.push(0xff);
        let data = fixture(&stream);
        assert!(
            decode(&data)
                .unwrap_err()
                .to_string()
                .contains("command reader limit")
        );
        assert!(
            decode_simulation(&data)
                .unwrap_err()
                .to_string()
                .contains("command reader limit")
        );
    }

    #[test]
    fn movement_bounds_include_unsewn_initial_and_final_jumps() {
        let data = fixture(&[0x97, 0xd0, 0, 10, 10, 0x97, 0xd0, 0, 0xff]);
        for design in [decode(&data).unwrap(), decode_simulation(&data).unwrap()] {
            assert_eq!(design.checked_dimensions(), (4010, 200));
            assert_eq!(design.bounds(), (2000, 0, 2010, 10));
            assert_eq!(design.stitches, 1);
        }
        let mut pes = b"#PES0001".to_vec();
        pes.extend(12u32.to_le_bytes());
        pes.extend(&data[8..]);
        assert_eq!(
            crate::brother::checked_pes_dimensions(&pes).unwrap(),
            (4010, 200)
        );
    }

    fn custom_fixture(version: &[u8; 8], before: usize, after: usize, hoop: bool) -> Vec<u8> {
        let mut header = version.to_vec();
        header.extend([0; 4]);
        header.extend([0; 4]);
        // Nonempty metadata strings ensure length prefixes are respected.
        header.extend([3, b'a', b'b', b'c', 0, 0, 0, 0]);
        if hoop {
            header.extend([0; 14]);
            header.extend([1, b'h']);
        }
        header.extend(vec![0; before]);
        header.extend([2, b'i', b'm']);
        header.extend(vec![0; after]);
        header.extend([0; 6]);
        header.extend(2u16.to_le_bytes());
        for rgb in [[0x12, 0x34, 0x56], [0xab, 0xcd, 0xef]] {
            header.extend([1, b'1']);
            header.extend(rgb);
            header.extend([0; 5]);
            header.extend([1, b'd', 1, b'b', 1, b'c']);
        }
        let offset = header.len() as u32;
        header[8..12].copy_from_slice(&offset.to_le_bytes());
        header.extend(&fixture(&[1, 2, 0xfe, 0xb0, 1, 3, 4, 0xff])[8..]);
        header
    }

    #[test]
    fn custom_pes_charts_feed_preview_and_simulation() {
        for (version, before, after, hoop) in [
            (b"#PES0050", 24, 24, false),
            (b"#PES0055", 24, 24, false),
            (b"#PES0056", 24, 24, false),
            (b"#PES0060", 36, 24, false),
            (b"#PES0070", 36, 24, false),
            (b"#PES0080", 38, 26, false),
            (b"#PES0090", 30, 34, true),
            (b"#PES0100", 38, 34, true),
        ] {
            let data = custom_fixture(version, before, after, hoop);
            let d = decode_simulation(&data).unwrap();
            assert_eq!(d.custom_colors, 2);
            assert!(d.svg().contains("#123456"));
            assert!(d.svg().contains("#abcdef"));
            assert_eq!(d.sequence[0].color, 0x123456);
            assert_eq!(d.sequence[2].color, 0xabcdef);
            let mut invalid = data;
            // Corrupt metadata length without affecting PEC offset.
            invalid[16] = 255;
            let d = decode(&invalid).unwrap();
            assert_eq!(d.custom_colors, 0);
            assert!(d.svg().contains("#ed171f"));
        }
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
