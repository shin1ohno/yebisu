//! Screens as flat numbers, so that one copy hands a whole frame to the page.
//!
//! A cell is four `u32`: symbol, foreground, background, look. The symbol is
//! the character's code point, or `CLUSTER | n` for the n-th entry of the
//! frame's cluster table when a cell holds more than one code point. The look
//! is the app's modifier bits plus `SPACER` for a wide character's second
//! column.

use sheprd_backend::FrameData;
use yebisu_predict::Overlay;

/// Set in a symbol that is an index into the cluster table.
pub(crate) const CLUSTER: u32 = 1 << 31;
/// Set in a look: the second column of a wide character.
pub(crate) const SPACER: u32 = 1 << 16;
/// Set in an overlay look: a typed character nobody has confirmed yet.
pub(crate) const UNCONFIRMED: u32 = 1 << 17;
/// Set in an overlay look: the character takes two columns.
pub(crate) const WIDE: u32 = 1 << 18;

#[derive(Debug, Default)]
pub(crate) struct Packed {
    pub(crate) clusters: Vec<String>,
}

impl Packed {
    fn symbol(&mut self, text: &str) -> u32 {
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (None, _) => u32::from(' '),
            (Some(only), None) => u32::from(only),
            _ => {
                let known = self.clusters.iter().position(|cluster| cluster == text);
                let index = known.unwrap_or_else(|| {
                    self.clusters.push(text.to_owned());
                    self.clusters.len() - 1
                });
                CLUSTER | u32::try_from(index).unwrap_or(0)
            }
        }
    }

    pub(crate) fn cells(&mut self, frame: &FrameData) -> Vec<u32> {
        let mut out = Vec::with_capacity(frame.cells.len() * 4);
        for cell in &frame.cells {
            let spacer = if cell.skip { SPACER } else { 0 };
            out.extend([
                self.symbol(&cell.symbol),
                cell.fg,
                cell.bg,
                u32::from(cell.modifier) | spacer,
            ]);
        }
        out
    }

    /// Six numbers a cell: x, y, then the four of a screen cell.
    pub(crate) fn overlay(&mut self, overlay: &Overlay) -> Vec<u32> {
        let mut out = Vec::with_capacity(overlay.cells.len() * 6);
        for cell in &overlay.cells {
            let unconfirmed = if cell.unconfirmed { UNCONFIRMED } else { 0 };
            let wide = if cell.width > 1 { WIDE } else { 0 };
            out.extend([
                u32::from(cell.x),
                u32::from(cell.y),
                self.symbol(&cell.symbol),
                cell.style.fg,
                cell.style.bg,
                u32::from(cell.style.modifier) | unconfirmed | wide,
            ]);
        }
        out
    }
}
