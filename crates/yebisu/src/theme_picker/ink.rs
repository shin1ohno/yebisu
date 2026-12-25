//! Text colours on the ground they are drawn on. A highlight (a selection, a
//! search match, the copy cursor) either has a colour of its own or tints the
//! cell; the cell's text must stay readable on it (Herdr issue 357).
use crate::{
    terminal::{HIDDEN, cell_colors},
    theme::{Selected, Theme},
};
use sheprd_client::protocol::CellData;

/// The least contrast of highlighted text (WCAG's limit for large text).
const READABLE: f32 = 3.;

/// Below this a colour all but disappears on its ground. Real themes keep
/// their text, and nearly all their cursor, well above it.
const VISIBLE: f32 = 1.5;

fn channels(colour: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((colour >> shift) & 0xff) as f32)
}

/// `over` laid on `base` with the opacity `alpha`.
pub(crate) fn mix(base: u32, over: u32, alpha: f32) -> u32 {
    let (base, over) = (channels(base), channels(over));
    base.iter().zip(over).fold(0, |mixed, (base, over)| {
        let channel = (base + (over - base) * alpha).round().clamp(0., 255.);
        (mixed << 8) | channel as u32
    })
}

fn luminance(colour: u32) -> f32 {
    let [r, g, b] = channels(colour).map(|channel| {
        let channel = channel / 255.;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The WCAG contrast ratio of two colours, 1 to 21.
pub(crate) fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `colour` while it can be seen on `ground`, else `other`.
pub(crate) fn visible(colour: u32, ground: u32, other: u32) -> u32 {
    if contrast(colour, ground) >= VISIBLE {
        colour
    } else {
        other
    }
}

/// Black or white, whichever stands out more on `ground`.
pub(crate) fn strongest(ground: u32) -> u32 {
    if contrast(0x000000, ground) > contrast(0xffffff, ground) {
        0x000000
    } else {
        0xffffff
    }
}

/// What a highlighted cell shows under its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Highlighted {
    pub(crate) ground: u32,
    /// A selection is one of the highlights.
    pub(crate) selected: bool,
}

impl Theme {
    /// The colour of a cell's text, graphics and decorations. Outside every
    /// highlight it is exactly the cell's; inside, the theme's selection
    /// colour, or the cell's own while that can be read.
    pub(crate) fn ink(&self, cell: &CellData, under: Option<Highlighted>) -> u32 {
        let own = cell_colors(cell, self).0;
        let Some(Highlighted { ground, selected }) = under else {
            return own;
        };
        // Highlighting concealed text must not show it: on a tint even the
        // cell's own background can be seen.
        if cell.modifier & HIDDEN != 0 {
            return ground;
        }
        let Selected {
            background,
            foreground,
        } = if selected {
            self.selected
        } else {
            Selected::default()
        };
        // A theme that sets both chose the pair itself.
        if let Some(text) = foreground
            && background == Some(ground)
        {
            return text;
        }
        let wanted = foreground.unwrap_or(own);
        if let Some(ink) = [wanted, self.foreground, self.background]
            .into_iter()
            .find(|ink| contrast(*ink, ground) >= READABLE)
        {
            return ink;
        }
        // One of the two always has at least 4.5:1.
        strongest(ground)
    }
}

#[cfg(test)]
#[path = "ink_tests.rs"]
mod tests;
