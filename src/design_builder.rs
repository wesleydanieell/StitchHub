// Shared geometry construction for formats that encode relative movements.
use crate::pec::{Command, DecodeMode, Design, Step};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) fn illustrative_color(block: usize) -> u32 {
    const COLORS: [u32; 8] = [
        0x2864ad, 0xc23d43, 0x258353, 0x9263bc, 0xd58a23, 0x238f9b, 0xb85d96, 0x60584e,
    ];
    COLORS[block % COLORS.len()]
}

pub(crate) struct Builder {
    design: Design,
    position: (i32, i32),
    bounds: (i32, i32, i32, i32),
    path: Vec<(i32, i32)>,
    color: u32,
    commands: usize,
    mode: DecodeMode,
}

impl Builder {
    pub fn new(color: u32, mode: DecodeMode) -> Self {
        Self {
            design: Design {
                width: 0,
                height: 0,
                colors: 1,
                custom_colors: 0,
                stitches: 0,
                jumps: 0,
                trims: 0,
                paths: vec![],
                sequence: vec![],
            },
            position: (0, 0),
            bounds: (0, 0, 0, 0),
            path: vec![],
            color,
            commands: 0,
            mode,
        }
    }
    pub fn position(&self) -> (i32, i32) {
        self.position
    }
    pub fn block(&self) -> usize {
        self.design.colors - 1
    }
    fn flush(&mut self) {
        if !self.path.is_empty() {
            self.design
                .paths
                .push((self.color, std::mem::take(&mut self.path)));
        }
    }
    pub fn push(&mut self, command: Command, dx: i32, dy: i32, next_color: u32) -> Result<()> {
        self.commands += 1;
        if self.commands > 2_000_000 {
            return Err("Design exceeds command reader limit".into());
        }
        let (x, y) = (
            self.position
                .0
                .checked_add(dx)
                .ok_or("Coordinate overflow")?,
            self.position
                .1
                .checked_add(dy)
                .ok_or("Coordinate overflow")?,
        );
        let (l, t, r, b) = self.bounds;
        let bounds = (l.min(x), t.min(y), r.max(x), b.max(y));
        if bounds.2.abs_diff(bounds.0) > u32::from(u16::MAX)
            || bounds.3.abs_diff(bounds.1) > u32::from(u16::MAX)
        {
            return Err("Design movement exceeds reader dimension limit".into());
        }
        if command == Command::Stitch {
            if self.design.stitches >= 1_000_000 {
                return Err("Design exceeds stitch reader limit".into());
            }
            if self.mode.geometry() {
                if self.path.is_empty() {
                    self.path.push(self.position);
                }
                self.path.push((x, y));
            }
            self.design.stitches += 1;
        } else {
            self.flush();
            match command {
                Command::ColorChange => {
                    self.design.colors += 1;
                    self.color = next_color;
                }
                Command::Jump => self.design.jumps += 1,
                Command::Trim => {
                    self.design.trims += 1;
                    self.design.jumps += usize::from(dx != 0 || dy != 0);
                }
                Command::Stop => {}
                Command::Stitch => unreachable!(),
            }
        }
        self.position = (x, y);
        self.bounds = bounds;
        if self.mode.sequence() {
            self.design.sequence.push(Step {
                x,
                y,
                color: self.color,
                block: self.block(),
                command,
            });
        }
        Ok(())
    }
    pub fn finish(mut self, custom_colors: usize) -> Result<Design> {
        if self.design.stitches == 0 {
            return Err("Design contains no stitches".into());
        }
        self.flush();
        let (l, t, r, b) = self.bounds;
        self.design.width =
            u16::try_from(r.abs_diff(l)).map_err(|_| "Design width exceeds reader limit")?;
        self.design.height =
            u16::try_from(b.abs_diff(t)).map_err(|_| "Design height exceeds reader limit")?;
        self.design.custom_colors = custom_colors.min(self.design.colors);
        Ok(self.design)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excessive_movement_is_rejected_before_recording() {
        let mut b = Builder::new(0, crate::pec::DecodeMode::Simulation);
        b.push(Command::Jump, 65_535, 0, 0).unwrap();
        assert!(b.push(Command::Stitch, 1, 0, 0).is_err());
        assert_eq!(b.position(), (65_535, 0));
        assert_eq!(b.design.sequence.len(), 1);
        assert_eq!(b.design.stitches, 0);
    }
}
