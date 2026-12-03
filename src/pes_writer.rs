// Experimental stitch-only PES v6 writer. The editable object tree is absent;
// the embedded PEC stitch stream and RGB thread chart are authoritative.
// Layout cross-checked with EmbroidePy/pyembroidery (MIT).
use crate::pec::{self, Command, Design};
use std::{io::Write, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case(ext))
}

pub(crate) fn supported(path: &Path) -> bool {
    ["pec", "dst", "jef", "exp", "vp3"]
        .iter()
        .any(|ext| extension(path, ext))
}

pub(crate) fn convert(source: &Path, destination: &Path) -> Result<()> {
    if !supported(source) || !extension(destination, "pes") {
        return Err(
            "Conversion requires PEC, DST, JEF, EXP or VP3 input and a new .pes output".into(),
        );
    }
    let design = Design::read_simulation(source)?;
    let data = encode(&design)?;
    // Never replace an existing file, including the source or a symlink.
    let mut output = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    if let Err(e) = output.write_all(&data).and_then(|_| output.sync_all()) {
        drop(output);
        let _ = std::fs::remove_file(destination);
        return Err(e.into());
    }
    Ok(())
}

fn short(data: &mut Vec<u8>, value: u16) {
    data.extend(value.to_le_bytes());
}

fn coordinate(data: &mut Vec<u8>, delta: i32, flag: u16) -> Result<()> {
    if !(-2047..=2047).contains(&delta) {
        return Err("Movement exceeds PES coordinate limit; no automatic subdivision".into());
    }
    if flag == 0 && (-64..=63).contains(&delta) {
        data.push((delta & 0x7f) as u8);
    } else {
        let value = 0x8000 | flag | ((delta & 0xfff) as u16);
        data.extend(value.to_be_bytes());
    }
    Ok(())
}

type StitchStream = (Vec<u8>, Vec<u32>, (u16, u16));
fn stitch_stream(design: &Design) -> Result<StitchStream> {
    let first = design
        .sequence
        .first()
        .ok_or("Missing source stitch sequence")?;
    if first.block != 0 || design.colors == 0 || design.colors > 127 {
        return Err("PES conversion supports 1–127 nonempty color blocks".into());
    }
    let mut colors = vec![first.color];
    let mut stream = Vec::new();
    let mut sewn = false;
    let (mut x, mut y) = (0i32, 0i32);
    let (mut l, mut t, mut r, mut b) = (0, 0, 0, 0);
    for step in &design.sequence {
        let dx = step.x.checked_sub(x).ok_or("X overflow")?;
        let dy = step.y.checked_sub(y).ok_or("Y overflow")?;
        match step.command {
            Command::Stop => {
                return Err("Explicit operator stops need a verified PES encoding".into());
            }
            Command::ColorChange => {
                if !sewn
                    || dx != 0
                    || dy != 0
                    || step.block != colors.len()
                    || colors.last() == Some(&step.color)
                {
                    return Err("Empty color block, moving color change or adjacent identical RGB cannot be converted faithfully".into());
                }
                colors.push(step.color);
                stream.extend([0xfe, 0xb0, if colors.len() % 2 == 0 { 2 } else { 1 }]);
                sewn = false;
            }
            command => {
                if step.block != colors.len() - 1 || colors.last() != Some(&step.color) {
                    return Err("Inconsistent color sequence".into());
                }
                let flag = match command {
                    Command::Stitch => {
                        sewn = true;
                        0
                    }
                    Command::Jump => 0x1000,
                    Command::Trim => 0x2000,
                    _ => unreachable!(),
                };
                coordinate(&mut stream, dx, flag)?;
                coordinate(&mut stream, dy, flag)?;
            }
        }
        (x, y) = (step.x, step.y);
        (l, t, r, b) = (l.min(x), t.min(y), r.max(x), b.max(y));
    }
    if !sewn || colors.len() != design.colors {
        return Err("Incomplete source color sequence".into());
    }
    let (w, h) = design.checked_dimensions();
    let width = u16::try_from(w.max(r.abs_diff(l))).map_err(|_| "PES width exceeds limit")?;
    let height = u16::try_from(h.max(b.abs_diff(t))).map_err(|_| "PES height exceeds limit")?;
    if width == 0 || height == 0 || width > 32767 || height > 32767 {
        return Err("Unsupported PES dimensions".into());
    }
    stream.push(0xff);
    Ok((stream, colors, (width, height)))
}

fn nearest(rgb: u32, previous: Option<u8>) -> u8 {
    // Avoid identical consecutive PEC indexes for distinct custom threads.
    (1..pec::PALETTE.len())
        .filter(|i| Some(*i as u8) != previous)
        .min_by_key(|&i| {
            [0, 8, 16]
                .into_iter()
                .map(|shift| {
                    let a = ((rgb >> shift) & 255) as i32;
                    let b = ((pec::PALETTE[i] >> shift) & 255) as i32;
                    (a - b).pow(2)
                })
                .sum::<i32>()
        })
        .unwrap() as u8
}

fn header(colors: &[u32], width: u16, height: u16) -> Vec<u8> {
    let mut data = b"#PES0060\0\0\0\0".to_vec();
    short(&mut data, 1);
    data.extend(b"02");
    data.extend([0; 5]);
    let w = width.div_ceil(10).max(100);
    let h = height.div_ceil(10).max(100);
    for value in [0, 0, w, h, 0, w, h, w, h, 100, 7, 19, 1, 1, 0, 100, 1, 0] {
        short(&mut data, value);
    }
    data.push(0);
    for value in [1f32, 0., 0., 1., 0., 0.] {
        data.extend(value.to_le_bytes());
    }
    data.extend([0; 6]);
    short(&mut data, colors.len() as u16);
    for &rgb in colors {
        data.push(0);
        data.extend(&rgb.to_be_bytes()[1..]);
        data.extend([0, 10, 0, 0, 0, 0, 0, 0]);
    }
    // No editable objects: stitch-only PES v6 envelope.
    data.extend([0; 11]);
    let offset = data.len() as u32;
    data[8..12].copy_from_slice(&offset.to_le_bytes());
    data
}

fn graphics(design: &Design, colors: usize) -> Vec<[u8; 228]> {
    let mut icons = vec![[0u8; 228]; colors + 1];
    let (l, t, r, b) = design.bounds();
    let scale = (42. / f64::from(r.abs_diff(l).max(1))).min(32. / f64::from(b.abs_diff(t).max(1)));
    let project = |x: i32, y: i32| {
        (
            ((f64::from(x) - f64::from(l)) * scale + (47. - f64::from(r.abs_diff(l)) * scale) / 2.)
                .round() as i32,
            ((f64::from(y) - f64::from(t)) * scale + (37. - f64::from(b.abs_diff(t)) * scale) / 2.)
                .round() as i32,
        )
    };
    let mut pos = (0, 0);
    for step in &design.sequence {
        if step.command == Command::Stitch {
            let (x, y) = project(pos.0, pos.1);
            let (nx, ny) = project(step.x, step.y);
            let n = (nx - x).abs().max((ny - y).abs()).max(1);
            for i in 0..=n {
                let px = (x + (nx - x) * i / n).clamp(0, 47) as usize;
                let py = (y + (ny - y) * i / n).clamp(0, 37) as usize;
                let index = py * 6 + px / 8;
                let bit = 1 << (px % 8);
                icons[0][index] |= bit;
                icons[step.block + 1][index] |= bit;
            }
        }
        pos = (step.x, step.y);
    }
    icons
}

pub(crate) fn encode(design: &Design) -> Result<Vec<u8>> {
    let (stream, colors, (width, height)) = stitch_stream(design)?;
    let mut data = header(&colors, width, height);
    let mut pec_header = [b' '; 512];
    pec_header[..3].copy_from_slice(b"LA:");
    pec_header[3..12].copy_from_slice(b"StitchHub");
    pec_header[19] = 13;
    pec_header[32] = 0xff;
    pec_header[33] = 0;
    pec_header[34] = 6;
    pec_header[35] = 38;
    pec_header[48] = (colors.len() - 1) as u8;
    let mut previous = None;
    for (i, &rgb) in colors.iter().enumerate() {
        let index = nearest(rgb, previous);
        pec_header[49 + i] = index;
        previous = Some(index);
    }
    data.extend(pec_header);
    data.extend([0, 0]);
    let length = u32::try_from(16 + stream.len())?;
    if length > 0xffffff {
        return Err("PEC stitch block exceeds length limit".into());
    }
    data.extend(&length.to_le_bytes()[..3]);
    data.extend([0x31, 0xff, 0xf0]);
    short(&mut data, width);
    short(&mut data, height);
    short(&mut data, 0x1e0);
    short(&mut data, 0x1b0);
    data.extend(stream);
    for icon in graphics(design, colors.len()) {
        data.extend(icon);
    }
    // v6 addendum with color indexes and RGB records.
    data.extend(&pec_header[48..49 + colors.len()]);
    data.resize(data.len() + 128 - (colors.len() + 1), 0x20);
    data.resize(data.len() + colors.len() * 144, 0);
    for rgb in &colors {
        data.extend(&rgb.to_le_bytes()[..3]);
    }
    short(&mut data, 0);

    let decoded = pec::decode_simulation(&data)?;
    if decoded.sequence != design.sequence
        || decoded.colors != design.colors
        || decoded.custom_colors != colors.len()
        || decoded.stitches != design.stitches
        || decoded.checked_dimensions() != (u32::from(width), u32::from(height))
    {
        return Err("PES round-trip validation failed".into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design_builder::Builder;
    #[test]
    fn exact_round_trip_preserves_signed_coordinates_colors_and_commands() {
        let mut b = Builder::new(0x123456, true);
        for (cmd, x, y, color) in [
            (Command::Jump, -64, 63, 0),
            (Command::Stitch, 2047, -2047, 0),
            (Command::Trim, 0, 0, 0),
            (Command::Jump, -127, 128, 0),
            (Command::ColorChange, 0, 0, 0xabcdef),
            (Command::Stitch, -63, 64, 0),
        ] {
            b.push(cmd, x, y, color).unwrap();
        }
        let d = b.finish(2).unwrap();
        let data = encode(&d).unwrap();
        let converted = pec::decode_simulation(&data).unwrap();
        assert_eq!(d.sequence, converted.sequence);
        assert_eq!(d.stitches, converted.stitches);
        assert_eq!(converted.custom_colors, 2);
        assert!(converted.svg().contains("#abcdef"));
        assert!(graphics(&d, 2)[0].iter().any(|&b| b != 0));
    }
    #[test]
    fn unsupported_commands_and_movements_are_not_silently_changed() {
        for (cmd, x, y) in [
            (Command::Stop, 0, 0),
            (Command::Stitch, 2048, 1),
            (Command::ColorChange, 0, 0),
        ] {
            let mut b = Builder::new(0x123456, true);
            b.push(Command::Stitch, 10, 20, 0).unwrap();
            b.push(cmd, x, y, 0x123456).unwrap();
            b.push(Command::Stitch, 10, 20, 0).unwrap();
            assert!(encode(&b.finish(0).unwrap()).is_err());
        }
    }
}
