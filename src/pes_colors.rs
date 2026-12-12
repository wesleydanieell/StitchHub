// PES thread record layout: https://edutechwiki.unige.ch/en/Embroidery_format_PES
// Version-specific header offsets and palette mapping cross-checked with
// EmbroidePy/pyembroidery PesReader and PecReader (MIT).
// Optional metadata must never invalidate an otherwise readable PEC block.

struct Header<'a>(&'a [u8]);

impl<'a> Header<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(value)
    }
    fn string(&mut self) -> Option<&'a [u8]> {
        let len = usize::from(self.take(1)?[0]);
        self.take(len)
    }
    fn short(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
}

pub(crate) struct Thread<'a> {
    pub rgb_offset: usize,
    pub color: u32,
    pub catalogue: &'a [u8],
    pub description: &'a [u8],
    pub brand: &'a [u8],
    pub chart: &'a [u8],
}

pub(crate) fn threads(data: &[u8]) -> Option<Vec<Thread<'_>>> {
    let version = data.get(..8)?;
    let (before_image, after_image, hoop_name) = match version {
        b"#PES0050" | b"#PES0055" | b"#PES0056" => (24, 24, false),
        b"#PES0060" | b"#PES0070" => (36, 24, false),
        b"#PES0080" => (38, 26, false),
        b"#PES0090" => (30, 34, true),
        b"#PES0100" => (38, 34, true),
        _ => return None,
    };
    let offset = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
    // Never read optional metadata from the embedded PEC block.
    let mut h = Header(data.get(12..offset)?);
    h.take(4)?;
    for _ in 0..5 {
        h.string()?;
    }
    if hoop_name {
        h.take(14)?;
        h.string()?;
    }
    h.take(before_image)?;
    h.string()?;
    h.take(after_image)?;
    // Complex pattern sections are not supported yet.
    for _ in 0..3 {
        if h.short()? != 0 {
            return None;
        }
    }
    let count = usize::from(h.short()?);
    if count == 0 || count > 256 {
        return None;
    }
    let mut threads = Vec::with_capacity(count);
    for _ in 0..count {
        let catalogue = h.string()?;
        let rgb_offset = offset - h.0.len();
        let rgb = h.take(3)?;
        let color = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
        h.take(5)?;
        let description = h.string()?;
        let brand = h.string()?;
        let chart = h.string()?;
        threads.push(Thread {
            rgb_offset,
            color,
            catalogue,
            description,
            brand,
            chart,
        });
    }
    Some(threads)
}

pub(crate) fn chart(data: &[u8]) -> Option<Vec<u32>> {
    Some(
        threads(data)?
            .into_iter()
            .map(|thread| thread.color)
            .collect(),
    )
}

// A full chart follows sewing order. A shorter chart assigns entries to
// distinct PEC indexes in first-use order, reusing earlier assignments.
pub(crate) fn map(chart: &[u32], indexes: &[u8], standard: &[u32]) -> (Vec<u32>, usize) {
    if !chart.is_empty() && chart.len() >= indexes.len() {
        return (chart[..indexes.len()].to_vec(), indexes.len());
    }
    let mut entries = vec![None; standard.len()];
    let mut next = chart.iter().copied();
    let mut custom = 0;
    let colors = indexes
        .iter()
        .map(|&i| {
            let index = usize::from(i) % standard.len();
            let (color, exact) = *entries[index].get_or_insert_with(|| {
                next.next()
                    .map_or((standard[index], false), |rgb| (rgb, true))
            });
            custom += usize::from(exact);
            color
        })
        .collect();
    (colors, custom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_and_indexed_charts_preserve_order_and_duplicates() {
        let p = [0, 1, 2, 3];
        assert_eq!(
            map(&[0x123456, 0xabcdef, 0x654321], &[1, 1, 2], &p),
            (vec![0x123456, 0xabcdef, 0x654321], 3)
        );
        assert_eq!(
            map(&[0x123456, 0xabcdef], &[1, 2, 1, 3], &p),
            (vec![0x123456, 0xabcdef, 0x123456, 3], 3)
        );
        assert_eq!(map(&[], &[1, 2, 1], &p), (vec![1, 2, 1], 0));
    }
}
