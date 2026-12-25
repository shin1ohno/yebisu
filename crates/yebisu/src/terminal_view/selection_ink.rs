//! What a paint's highlighted cells show under their text. A selection, a
//! search match and the copy cursor tint a cell between its background and its
//! glyph, so a colour its program chose for the untinted background can vanish
//! on the tint (issue #357); `Theme::ink` then finds one that reads.
use super::{Highlight, Span, Tint, area::clip};
use crate::{
    terminal::cell_background,
    theme::Theme,
    theme_picker::ink::{Highlighted, mix},
};
use gpui::Rgba;
use sheprd_client::protocol::{CellData, FrameData};
use std::collections::HashMap;

/// The highlighted cells of one paint, by cell index.
pub(super) struct Inks {
    highlighted: HashMap<usize, Highlighted>,
}

impl Inks {
    pub(super) fn new(
        frame: &FrameData,
        highlights: &[Highlight],
        area: &[Span],
        theme: &Theme,
    ) -> Self {
        let mut highlighted = HashMap::new();
        let width = usize::from(frame.width);
        for Highlight { row, columns, tint } in &clip(highlights, area) {
            let color = tint.color(theme);
            for column in columns.start..columns.end.min(frame.width) {
                let index = usize::from(*row) * width + usize::from(column);
                let Some(cell) = frame.cells.get(index) else {
                    break;
                };
                // Overlapping tints stack in the order they are painted.
                let under = highlighted.entry(index).or_insert_with(|| Highlighted {
                    ground: cell_background(cell, theme),
                    selected: false,
                });
                under.ground = over(under.ground, color);
                under.selected |= *tint == Tint::Selection;
            }
        }
        Self { highlighted }
    }

    /// The colour the text of the cell at `index` is drawn in.
    pub(super) fn of(&self, index: usize, cell: &CellData, theme: &Theme) -> u32 {
        theme.ink(cell, self.highlighted.get(&index).copied())
    }
}

/// `tint` drawn over the opaque `ground`.
fn over(ground: u32, tint: Rgba) -> u32 {
    let byte = |value: f32| (value * 255.).round() as u32;
    let color = (byte(tint.r) << 16) | (byte(tint.g) << 8) | byte(tint.b);
    mix(ground, color, tint.a)
}
