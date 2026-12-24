//! What the engine asks the view to draw over the confirmed frame.

use crate::screen::Style;
use std::fmt;

/// One predicted cell, in the coordinates of the screen last confirmed.
#[derive(Clone, PartialEq, Eq)]
pub struct OverlayCell {
    pub x: u16,
    pub y: u16,
    /// The character, or one space where the guess erases.
    pub symbol: String,
    pub style: Style,
    /// Columns taken: 1 or 2.
    pub width: u8,
    /// A typed character nobody has confirmed yet: drawn apart from a
    /// confirmed one. Cells that only moved or were erased are not marked.
    pub unconfirmed: bool,
}

/// Never prints the character.
impl fmt::Debug for OverlayCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OverlayCell")
            .field("x", &self.x)
            .field("y", &self.y)
            .field("width", &self.width)
            .field("unconfirmed", &self.unconfirmed)
            .finish_non_exhaustive()
    }
}

/// The whole guess: replaces nothing in the confirmed frame, which stays
/// what selection, links, search and history read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlay {
    pub cells: Vec<OverlayCell>,
    /// Where the caret is once every pending key has taken effect. The view
    /// draws the cursor and places the IME candidate window here.
    pub caret: Option<(u16, u16)>,
}
