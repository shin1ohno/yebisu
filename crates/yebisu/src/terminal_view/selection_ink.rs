//! What a paint's highlighted cells show under their text. A selection, a
//! search match and the copy cursor tint a cell between its background and its
//! glyph, so a colour its program chose for the untinted background can vanish
//! on the tint (issue #357); `Theme::ink` then finds one that reads.
use super::{Highlight, Span, Tint, area::clip};
use crate::{
    terminal::{HIDDEN, cell_colors},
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
                    ground: cell_colors(cell, theme).1,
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

    /// The colour of a line, a block or a prompt separator. It meets the
    /// backgrounds beside it, so it keeps its program's exact colour; only a
    /// concealed one and a theme's own selection colour take its place.
    pub(super) fn drawing(&self, index: usize, cell: &CellData, theme: &Theme) -> u32 {
        let under = self.highlighted.get(&index).filter(|under| {
            cell.modifier & HIDDEN != 0 || (under.selected && theme.selected.foreground.is_some())
        });
        theme.ink(cell, under.copied())
    }
}

/// `tint` drawn over the opaque `ground`.
fn over(ground: u32, tint: Rgba) -> u32 {
    let byte = |value: f32| (value * 255.).round() as u32;
    let color = (byte(tint.r) << 16) | (byte(tint.g) << 8) | byte(tint.b);
    mix(ground, color, tint.a)
}
