use crate::pec::{Command, Step};
use cairo::Context;
use std::{collections::HashMap, ops::Range};

pub(crate) type ColorOverrides = HashMap<usize, u32>;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ColorBlock {
    pub index: usize,
    pub end: usize,
    pub start: usize,
    pub color: u32,
    pub stitches: usize,
}
pub(crate) fn color_blocks(sequence: &[Step]) -> Vec<ColorBlock> {
    let mut blocks = Vec::<ColorBlock>::new();
    let mut previous = None;
    for (i, step) in sequence.iter().enumerate() {
        if previous != Some(step.block) {
            if let Some(previous) = blocks.last_mut() {
                previous.end = i;
            }
            blocks.push(ColorBlock {
                index: step.block,
                end: sequence.len(),
                start: if step.command == Command::ColorChange {
                    i + 1
                } else {
                    i
                },
                color: step.color,
                stitches: 0,
            });
            previous = Some(step.block);
        }
        if step.command == Command::Stitch {
            blocks.last_mut().unwrap().stitches += 1;
        }
    }
    blocks
}
pub(crate) fn effective_color(colors: &ColorOverrides, index: usize, original: u32) -> u32 {
    colors.get(&index).copied().unwrap_or(original)
}

pub(crate) fn rgb(cr: &cairo::Context, color: u32) {
    cr.set_source_rgb(
        f64::from((color >> 16) & 255) / 255.,
        f64::from((color >> 8) & 255) / 255.,
        f64::from(color & 255) / 255.,
    );
}

pub(crate) fn draw_sequence(
    cr: &Context,
    sequence: &[Step],
    range: Range<usize>,
    project: impl Fn(i32, i32) -> (f64, f64),
    color: impl Fn(&Step) -> u32,
    travel: bool,
    width: f64,
) {
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    let mut previous = range
        .start
        .checked_sub(1)
        .and_then(|i| sequence.get(i))
        .map_or((0, 0), |s| (s.x, s.y));
    // Stroke contiguous runs together rather than once per stitch.
    let mut thread = None;
    for (index, step) in sequence[range].iter().enumerate() {
        let from = project(previous.0, previous.1);
        let to = project(step.x, step.y);
        if step.command == Command::Stitch {
            let color = color(step);
            if thread != Some(color) || index % 4096 == 0 {
                if thread.is_some() {
                    let _ = cr.stroke();
                }
                rgb(cr, color);
                cr.set_line_width(width);
                cr.move_to(from.0, from.1);
                thread = Some(color);
            }
            cr.line_to(to.0, to.1);
        } else {
            if thread.take().is_some() {
                let _ = cr.stroke();
            }
            if travel && matches!(step.command, Command::Jump | Command::Trim) {
                cr.set_source_rgba(0.35, 0.35, 0.35, 0.65);
                cr.set_line_width(0.8);
                cr.set_dash(&[3., 3.], 0.);
                cr.move_to(from.0, from.1);
                cr.line_to(to.0, to.1);
                let _ = cr.stroke();
                cr.set_dash(&[], 0.);
                if step.command == Command::Trim {
                    cr.set_source_rgb(0.75, 0.11, 0.16);
                    cr.set_line_width(1.5);
                    cr.move_to(from.0 - 3., from.1 - 3.);
                    cr.line_to(from.0 + 3., from.1 + 3.);
                    cr.move_to(from.0 - 3., from.1 + 3.);
                    cr.line_to(from.0 + 3., from.1 - 3.);
                    let _ = cr.stroke();
                }
            }
        }
        previous = (step.x, step.y);
    }
    if thread.is_some() {
        let _ = cr.stroke();
    }
}
