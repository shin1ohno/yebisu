//! The part of a confirmed frame the engine reads: the focused pane's cells
//! or the popup's, in their own coordinates.
use crate::{handoff::cells::continuations, terminal::InputTarget};
use sheprd_client::protocol::{CellData, FrameData, PaneSurfaceFrame};
use yebisu_predict::{Cell, Cursor, Screen, Style, herdr::Pane};

/// Where the input target's cells are in a surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Region {
    popup: bool,
    x: u16,
    y: u16,
    cols: u16,
    rows: u16,
}

impl Region {
    /// `None` where nothing may be guessed: no such pane or popup, or a pane
    /// that shows its scrollback.
    pub(super) fn of(surface: &PaneSurfaceFrame, target: &InputTarget) -> Option<Self> {
        let whole = |popup: bool, frame: &FrameData| Self {
            popup,
            x: 0,
            y: 0,
            cols: frame.width,
            rows: frame.height,
        };
        match target {
            InputTarget::Popup(id) => {
                let popup = surface.popup.as_ref()?;
                (popup.terminal_id == *id).then(|| whole(true, &popup.frame))
            }
            // A frame that lists no pane is the one pane's own.
            InputTarget::Pane(_) if surface.panes.is_empty() => Some(whole(false, &surface.frame)),
            InputTarget::Pane(id) => {
                let pane = surface.panes.iter().find(|pane| pane.pane_id == *id)?;
                if pane
                    .scroll
                    .is_some_and(|scroll| scroll.offset_from_bottom > 0)
                {
                    return None;
                }
                let rect = pane.inner_rect;
                Some(Self {
                    popup: false,
                    x: rect.x,
                    y: rect.y,
                    cols: rect.width,
                    rows: rect.height,
                })
            }
        }
    }

    pub(super) fn frame<'a>(&self, surface: &'a PaneSurfaceFrame) -> Option<&'a FrameData> {
        if self.popup {
            surface.popup.as_ref().map(|popup| &popup.frame)
        } else {
            Some(&surface.frame)
        }
    }

    pub(super) fn frame_mut<'a>(
        &self,
        surface: &'a mut PaneSurfaceFrame,
    ) -> Option<&'a mut FrameData> {
        if self.popup {
            surface.popup.as_mut().map(|popup| &mut popup.frame)
        } else {
            Some(&mut surface.frame)
        }
    }

    /// The frame's cell for the region's `(x, y)`; `None` outside it.
    pub(super) fn global(&self, x: u16, y: u16) -> Option<(u16, u16)> {
        (x < self.cols && y < self.rows)
            .then(|| Some((self.x.checked_add(x)?, self.y.checked_add(y)?)))
            .flatten()
    }
}

/// The region as the engine's screen.
///
/// Herdr 1 sends two things in its own way, which are read here as Herdr 2
/// sends them. The second column of a wide character is an empty or a blank
/// cell without `skip`. And reverse video arrives as exchanged colours
/// without `REVERSED`, so a program that hides the cursor and draws its own
/// caret shows it only as a lone cell of another ground at the hidden cursor.
pub(super) struct Reader<'a> {
    pane: Pane<'a>,
    /// Herdr 1: per cell of the region, whether it continues the one before.
    spacers: Vec<bool>,
    caret: Option<(u16, u16, Style)>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(
        surface: &'a PaneSurfaceFrame,
        region: &Region,
        herdr1: bool,
    ) -> Option<Self> {
        let mut reader = Self {
            pane: Pane {
                frame: region.frame(surface)?,
                x: region.x,
                y: region.y,
                cols: region.cols,
                rows: region.rows,
            },
            spacers: Vec::new(),
            caret: None,
        };
        if herdr1 {
            let (_, rows) = reader.size();
            for y in 0..rows {
                reader.spacers.extend(continuations(reader.row(y)));
            }
            reader.caret = reader.exchanged_caret();
        }
        Some(reader)
    }

    fn row(&self, y: u16) -> &'a [CellData] {
        let (cols, _) = self.pane.size();
        let start = usize::from(self.pane.y + y) * usize::from(self.pane.frame.width)
            + usize::from(self.pane.x);
        self.pane
            .frame
            .cells
            .get(start..start + usize::from(cols))
            .unwrap_or_default()
    }

    fn spacer(&self, x: u16, y: u16) -> bool {
        let (cols, _) = self.pane.size();
        let at = usize::from(y) * usize::from(cols) + usize::from(x);
        self.spacers.get(at).copied().unwrap_or(false)
    }

    /// The caret the program drew by exchanging colours: its cell, and its
    /// look as `REVERSED` over the ground around it.
    pub(super) fn drawn_caret(&self) -> Option<(u16, u16, Style)> {
        self.caret
    }

    /// The hidden cursor's cell, if its ground differs from both neighbours':
    /// its look as `REVERSED` over the ground of the text around it.
    fn exchanged_caret(&self) -> Option<(u16, u16, Style)> {
        let cursor = self.pane.cursor().filter(|cursor| !cursor.visible)?;
        let (x, y) = (cursor.x, cursor.y);
        let ground = |x: u16| self.pane.cell(x, y).map(|cell| cell.style.bg);
        let own = self.pane.cell(x, y)?.style;
        let after = x + if self.spacer(x + 1, y) { 2 } else { 1 };
        let (before, after) = (x.checked_sub(1).and_then(ground), ground(after));
        let around = before.or(after)?;
        let lone = [before, after]
            .into_iter()
            .flatten()
            .all(|beside| beside == around);
        (lone && own.bg != around && !own.reversed()).then_some((
            x,
            y,
            Style {
                fg: own.bg,
                bg: around,
                modifier: own.modifier | Style::REVERSED,
            },
        ))
    }
}

impl Screen for Reader<'_> {
    fn size(&self) -> (u16, u16) {
        self.pane.size()
    }

    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
        let mut cell = self.pane.cell(x, y)?;
        if self.spacer(x, y) {
            cell.symbol = "";
            cell.spacer = true;
        }
        if let Some((at, row, style)) = self.caret
            && (at, row) == (x, y)
        {
            cell.style = style;
        }
        Some(cell)
    }

    fn cursor(&self) -> Option<Cursor> {
        self.pane.cursor()
    }
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
