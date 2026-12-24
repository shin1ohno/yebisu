//! The text colour of highlighted cells. A selection, a search match and the
//! copy cursor tint a cell between its background and its glyph, so a colour
//! its program chose for the untinted background can vanish on the tint
//! (issue #357). Such text is drawn in a colour that reads instead; text that
//! already reads, and every cell outside a highlight, keeps its own.
use super::{Highlight, Span, area::clip};
use crate::{
    terminal::{HIDDEN, cell_colors},
    theme::Theme,
};
use gpui::Rgba;
use sheprd_client::protocol::{CellData, FrameData};
use std::collections::HashMap;

/// The least contrast of highlighted text with the tint under it.
const READABLE: f32 = 3.;

/// What one paint's highlighted cells show under their text, by cell index.
pub(super) struct Inks {
    grounds: HashMap<usize, u32>,
}

impl Inks {
    pub(super) fn new(
        frame: &FrameData,
        highlights: &[Highlight],
        area: &[Span],
        theme: &Theme,
    ) -> Self {
        let mut grounds = HashMap::new();
        let width = usize::from(frame.width);
        for Highlight { row, columns, tint } in &clip(highlights, area) {
            let tint = tint.color(theme);
            for column in columns.start..columns.end.min(frame.width) {
                let index = usize::from(*row) * width + usize::from(column);
                let Some(cell) = frame.cells.get(index) else {
                    break;
                };
                // Overlapping tints stack in the order they are painted.
                let ground = grounds
                    .entry(index)
                    .or_insert_with(|| cell_colors(cell, theme).1);
                *ground = over(*ground, tint);
            }
        }
        Self { grounds }
    }

    /// The colour the text of the cell at `index` is drawn in.
    pub(super) fn of(&self, index: usize, cell: &CellData, theme: &Theme) -> u32 {
        let own = cell_colors(cell, theme).0;
        // Selecting concealed text must not reveal it.
        if cell.modifier & HIDDEN != 0 {
            return own;
        }
        let Some(&ground) = self.grounds.get(&index) else {
            return own;
        };
        if let Some(ink) = [own, theme.foreground]
            .into_iter()
            .find(|ink| contrast(*ink, ground) >= READABLE)
        {
            return ink;
        }
        // One of the two always has at least 4.5:1.
        if contrast(0xffffff, ground) >= contrast(0, ground) {
            0xffffff
        } else {
            0
        }
    }
}

/// `tint` drawn over the opaque `ground`.
fn over(ground: u32, tint: Rgba) -> u32 {
    let channel = |shift: u32, tinted: f32| {
        let under = ((ground >> shift) & 0xff) as f32;
        let mixed = under + (tinted * 255. - under) * tint.a;
        (mixed.round().clamp(0., 255.) as u32) << shift
    };
    channel(16, tint.r) | channel(8, tint.g) | channel(0, tint.b)
}

/// The WCAG contrast ratio of two opaque colours.
pub(crate) fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(rgb: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((rgb >> shift) & 0xff) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}
