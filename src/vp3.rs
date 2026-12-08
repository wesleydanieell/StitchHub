// VP3 nested block structure cross-checked with EmbroidePy/pyembroidery
// Vp3Reader and Vp3Writer (MIT). Coordinates use tenths of a millimeter.
use crate::{
    design_builder::Builder,
    pec::{Command, DecodeMode, Design},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(n).ok_or("Truncated VP3 block")?;
        self.0 = rest;
        Ok(part)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn string(&mut self) -> Result<()> {
        let n = self.u16()? as usize;
        self.take(n)?;
        Ok(())
    }
    fn block(&mut self, kind: u8) -> Result<Self> {
        if self.take(3)? != [0, kind, 0] {
            return Err("Invalid VP3 block tag".into());
        }
        let length = usize::try_from(self.i32()?).map_err(|_| "Invalid VP3 block length")?;
        Ok(Self(self.take(length)?))
    }
}

fn coordinate(center: i32, offset: i32, invert: bool) -> Result<i32> {
    let value = i64::from(center) + i64::from(offset);
    let value = if invert { -value } else { value };
    Ok(i32::try_from((value + value.signum() * 50) / 100)?)
}

fn thread(reader: &mut Reader<'_>) -> Result<u32> {
    let info = reader.take(2)?;
    if info[0] != 1 {
        return Err("Multi-color VP3 threads are not supported".into());
    }
    let rgb = reader.take(3)?;
    let color = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
    reader.take(5)?;
    for _ in 0..3 {
        reader.string()?;
    }
    Ok(color)
}

fn stitches(mut r: Reader<'_>, builder: &mut Builder) -> Result<()> {
    if r.take(3)? != [0x0a, 0xf6, 0] {
        return Err("Invalid VP3 stitch header".into());
    }
    while !r.0.is_empty() {
        let [a, b]: [u8; 2] = r.take(2)?.try_into()?;
        if a != 0x80 {
            builder.push(Command::Stitch, i32::from(a as i8), i32::from(b as i8), 0)?;
            continue;
        }
        match b {
            1 => {
                let x = i16::from_be_bytes(r.take(2)?.try_into()?);
                let y = i16::from_be_bytes(r.take(2)?.try_into()?);
                if r.take(2)? != [0x80, 2] {
                    return Err("Invalid VP3 long movement suffix".into());
                }
                // VP3's long movement uses the stitch encoding; preserve it
                // rather than heuristically converting it into a jump.
                builder.push(Command::Stitch, i32::from(x), i32::from(y), 0)?;
            }
            3 => builder.push(Command::Trim, 0, 0, 0)?,
            _ => return Err(format!("Unsupported VP3 command 0x{b:02X}").into()),
        }
    }
    Ok(())
}

pub(crate) fn decode(data: &[u8], mode: DecodeMode) -> Result<Design> {
    let mut r = Reader(data);
    if r.take(6)? != b"%vsm%\0" {
        return Err("Invalid VP3 signature".into());
    }
    r.string()?;
    let mut file = r.block(2)?;
    file.string()?;
    file.take(24)?;
    if file.take(1)?[0] != 1 {
        return Err("Multiple VP3 designs are not supported".into());
    }
    let mut design = file.block(3)?;
    let center_x = design.i32()?;
    let center_y = design.i32()?;
    design.take(27)?;
    design.string()?;
    design.take(24)?;
    design.string()?;
    let count = usize::from(design.u16()?);
    if count == 0 {
        return Err("Missing VP3 color blocks".into());
    }
    let mut builder = None::<Builder>;
    for _ in 0..count {
        let mut block = design.block(5)?;
        let x = coordinate(center_x, block.i32()?, false)?;
        let y = coordinate(center_y, block.i32()?, true)?;
        let color = thread(&mut block)?;
        block.take(8)?; // block displacement metadata
        let stream = block.block(1)?;
        if !matches!(block.0, [] | [0]) {
            return Err("Unexpected VP3 color block trailer".into());
        }
        let b = match &mut builder {
            Some(b) => {
                b.push(Command::ColorChange, 0, 0, color)?;
                b
            }
            None => builder.insert(Builder::new(color, mode)),
        };
        let (px, py) = b.position();
        if x != px || y != py {
            b.push(
                Command::Jump,
                x.checked_sub(px).ok_or("VP3 X overflow")?,
                y.checked_sub(py).ok_or("VP3 Y overflow")?,
                0,
            )?;
        }
        stitches(stream, b)?;
    }
    if !design.0.is_empty() || !file.0.is_empty() {
        return Err("Unexpected VP3 design data".into());
    }
    builder.ok_or("Missing VP3 geometry")?.finish(count)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    fn block(kind: u8, content: Vec<u8>) -> Vec<u8> {
        let mut b = vec![0, kind, 0];
        b.extend((content.len() as i32).to_be_bytes());
        b.extend(content);
        b
    }
    fn color(x: i32, y: i32, rgb: [u8; 3], commands: &[u8]) -> Vec<u8> {
        let mut b = x.to_be_bytes().to_vec();
        b.extend(y.to_be_bytes());
        b.extend([1, 0]);
        b.extend(rgb);
        b.extend([0; 11]); // thread info and three empty strings
        b.extend([0; 8]);
        let mut stream = vec![0x0a, 0xf6, 0];
        stream.extend(commands);
        b.extend(block(1, stream));
        b.push(0);
        block(5, b)
    }
    pub(crate) fn fixture() -> Vec<u8> {
        let mut design = vec![0; 8 + 27 + 2 + 24 + 2];
        design.extend(2u16.to_be_bytes());
        design.extend(color(
            1000,
            0,
            [0x12, 0x34, 0x56],
            &[10, 0, 0x80, 3, 0x80, 1, 0, 130, 0xff, 0x7e, 0x80, 2],
        ));
        design.extend(color(0, -2000, [0xab, 0xcd, 0xef], &[5, 5]));
        let mut file = vec![0; 2 + 24];
        file.push(1);
        file.extend(block(3, design));
        let mut result = b"%vsm%\0\0\0".to_vec();
        result.extend(block(2, file));
        result
    }
    #[test]
    fn preserves_block_origins_long_stitches_and_trims() {
        let d = decode(&fixture(), DecodeMode::Simulation).unwrap();
        let metadata = decode(&fixture(), DecodeMode::Metadata).unwrap();
        assert_eq!(metadata.metadata(), d.metadata());
        assert!(metadata.paths.is_empty() && metadata.sequence.is_empty());
        assert_eq!(
            (
                d.width,
                d.height,
                d.stitches,
                d.colors,
                d.custom_colors,
                d.jumps,
                d.trims
            ),
            (150, 155, 3, 2, 2, 2, 1)
        );
        assert_eq!(
            d.sequence
                .iter()
                .map(|s| (s.x, s.y, s.command))
                .collect::<Vec<_>>(),
            [
                (10, 0, Command::Jump),
                (20, 0, Command::Stitch),
                (20, 0, Command::Trim),
                (150, -130, Command::Stitch),
                (150, -130, Command::ColorChange),
                (0, 20, Command::Jump),
                (5, 25, Command::Stitch)
            ]
        );
        assert!(d.svg().contains("#123456"));
        assert!(d.svg().contains("#abcdef"));
        assert!(
            decode(&fixture(), DecodeMode::Preview)
                .unwrap()
                .sequence
                .is_empty()
        );
    }
    #[test]
    fn rejects_truncated_and_invalid_nested_lengths() {
        let data = fixture();
        for n in 0..data.len() {
            assert!(
                decode(&data[..n], DecodeMode::Preview).is_err(),
                "prefix {n}"
            );
        }
        let mut invalid = data.clone();
        invalid[11..15].copy_from_slice(&i32::MAX.to_be_bytes());
        assert!(decode(&invalid, DecodeMode::Preview).is_err());
        assert_eq!(coordinate(100, 50, false).unwrap(), 2);
        assert_eq!(coordinate(100, 50, true).unwrap(), -2);
    }
}
