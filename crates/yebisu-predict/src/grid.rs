//! The engine's own copy of the last confirmed screen.

use crate::{Cursor, Screen, Style, boxfind::Outside, sym::Sym};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub(crate) sym: Sym,
    pub(crate) style: Style,
    pub(crate) spacer: bool,
}

/// How the program shows its caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaretKind {
    /// The terminal's own cursor.
    Hardware,
    /// A cell the program paints while it hides the cursor, with the look it
    /// gave that cell: reverse video, or swapped colours where the server
    /// has already resolved it (Herdr 1).
    Drawn(Style),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Caret {
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) kind: CaretKind,
    pub(crate) shape: u8,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Grid {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    slots: Vec<Slot>,
    pub(crate) caret: Option<Caret>,
    /// The terminal's own cursor, hidden or not, stands on the caret.
    pub(crate) parked: bool,
    /// What is known about input boxes beside the cells.
    pub(crate) outside: Outside,
}

impl Grid {
    pub(crate) fn read(&mut self, screen: &dyn Screen) {
        (self.cols, self.rows) = screen.size();
        self.slots.clear();
        self.slots
            .reserve(usize::from(self.cols) * usize::from(self.rows));
        for y in 0..self.rows {
            for x in 0..self.cols {
                let slot = screen.cell(x, y).map_or_else(
                    || Slot {
                        sym: Sym::new(" "),
                        style: Style::default(),
                        spacer: false,
                    },
                    |cell| Slot {
                        sym: Sym::new(cell.symbol),
                        style: cell.style,
                        spacer: cell.spacer,
                    },
                );
                self.slots.push(slot);
            }
        }
        self.caret = self.find_caret(screen.cursor());
        self.parked = self.caret.is_some_and(|caret| {
            screen
                .cursor()
                .is_some_and(|cursor| (cursor.x, cursor.y) == (caret.x, caret.y))
        });
    }

    pub(crate) fn slot(&self, x: u16, y: u16) -> Option<&Slot> {
        if x >= self.cols {
            return None;
        }
        self.slots
            .get(usize::from(y) * usize::from(self.cols) + usize::from(x))
    }

    pub(crate) fn blank(&self, x: u16, y: u16) -> bool {
        self.slot(x, y)
            .is_none_or(|slot| !slot.spacer && slot.sym.blank())
    }

    /// One row's text without trailing blanks, for markers such as a mode
    /// line.
    pub(crate) fn row_text(&self, y: u16) -> String {
        let mut text = String::new();
        for x in 0..self.cols {
            if let Some(slot) = self.slot(x, y)
                && !slot.spacer
            {
                text.push_str(slot.sym.as_str());
            }
        }
        text.truncate(text.trim_end().len());
        text
    }

    /// The hardware cursor while it shows; else the one lone reverse-video
    /// cell, which programs that hide the cursor draw as their caret. More
    /// than one candidate is a selection or a menu: no caret.
    fn find_caret(&self, cursor: Option<Cursor>) -> Option<Caret> {
        if let Some(cursor) = cursor.filter(|cursor| cursor.visible) {
            return Some(Caret {
                x: cursor.x,
                y: cursor.y,
                kind: CaretKind::Hardware,
                shape: cursor.shape,
            });
        }
        // Claude Code hides the cursor but leaves it parked on the cell it
        // paints as the caret.
        if let Some(cursor) = cursor
            && let Some(slot) = self.slot(cursor.x, cursor.y)
            && self.stands_out(cursor.x, cursor.y, slot.style)
        {
            return Some(Caret {
                x: cursor.x,
                y: cursor.y,
                kind: CaretKind::Drawn(slot.style),
                shape: 0,
            });
        }
        let reversed = |x: Option<u16>, y: u16| {
            x.and_then(|x| self.slot(x, y))
                .is_some_and(|slot| slot.style.reversed())
        };
        let mut found = None;
        for y in 0..self.rows {
            for x in 0..self.cols {
                if !reversed(Some(x), y) || reversed(x.checked_sub(1), y) {
                    continue;
                }
                let wide = self.slot(x + 1, y).is_some_and(|slot| slot.spacer);
                if reversed(Some(x + if wide { 2 } else { 1 }), y) || found.is_some() {
                    return None;
                }
                let style = self.slot(x, y).map(|slot| slot.style).unwrap_or_default();
                found = Some(Caret {
                    x,
                    y,
                    kind: CaretKind::Drawn(style),
                    shape: 0,
                });
            }
        }
        found
    }

    /// Whether the cell looks like a painted caret: reversed, or on a
    /// background neither neighbour has.
    fn stands_out(&self, x: u16, y: u16, style: Style) -> bool {
        let wide = self.slot(x + 1, y).is_some_and(|slot| slot.spacer);
        let sides = [x.checked_sub(1), Some(x + if wide { 2 } else { 1 })];
        let unlike = |x: Option<u16>| {
            x.and_then(|x| self.slot(x, y)).is_none_or(|slot| {
                slot.style.reversed() != style.reversed() || slot.style.bg != style.bg
            })
        };
        (style.reversed() || style.bg != 0) && sides.into_iter().all(unlike)
    }
}
