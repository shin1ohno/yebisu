//! What the hand sees: the rows of the terminal, the marked text and where the
//! candidate window is. The answers to the session's questions come from here.
//!
//! The marked text is found by the row yebisu fills and underlines for it, in
//! the quads of the last frame, and not by what yebisu says of itself. GPUI's
//! test platform draws no glyphs and gives each UTF-16 unit the same width, so
//! the clause's place follows from that row. The terminal's text is read from
//! the frame the painter was given.
use super::{ipad::Ipad, keyboard::utf16};
use gpui::{Bounds, Pixels, point, px, size};
use unicode_width::UnicodeWidthStr;

/// How much of the marked text was on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Sight {
    #[default]
    Whole,
    Partly,
    Gone,
}

impl Ipad<'_> {
    /// The eyes stay on the screen while the hand works.
    pub(super) fn look(&mut self) {
        self.notice_drop();
        if self.composing.is_some() {
            let now = match self.marked_row() {
                None => Sight::Gone,
                Some((_, false)) => Sight::Partly,
                Some((_, true)) => Sight::Whole,
            };
            self.marked_text = self.marked_text.max(now);
        }
    }

    /// The row with the marked text, and whether all of it is visible: inside the
    /// terminal, and with the session's card beside it.
    pub(super) fn marked_row(&mut self) -> Option<(Bounds<Pixels>, bool)> {
        self.composing.as_ref()?;
        let card = self.card();
        let (row, whole) = self.painted_mark()?;
        let covered = card.is_some_and(|card| card.intersects(&row));
        Some((row, whole && !covered))
    }

    fn painted_mark(&mut self) -> Option<(Bounds<Pixels>, bool)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            let points = |bounds: Bounds<gpui::ScaledPixels>| {
                let points = |value: gpui::ScaledPixels| px(value.0 / scale);
                Bounds::new(
                    point(points(bounds.origin.x), points(bounds.origin.y)),
                    size(points(bounds.size.width), points(bounds.size.height)),
                )
            };
            let quads = window.painted_quads();
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.1);
            // `paint_composition`: a row, and a line of one point 2 points
            // above its end.
            quads.windows(2).find_map(|pair| {
                let (row, line) = (points(pair[0].bounds), points(pair[1].bounds));
                let found = near(line.size.height, px(1.))
                    && row.size.height > px(4.)
                    && near(line.left(), row.left())
                    && near(line.size.width, row.size.width)
                    && near(line.top(), row.bottom() - px(2.));
                let mask = points(pair[0].content_mask.bounds);
                let whole = mask.left() <= row.left() + px(0.1)
                    && mask.right() >= row.right() - px(0.1)
                    && mask.top() <= row.top() + px(0.1)
                    && mask.bottom() >= row.bottom() - px(0.1);
                found.then_some((row, whole))
            })
        })
    }

    /// Where the candidate window is, in the words of the card's choices.
    pub(super) fn candidate_window(&mut self) -> &'static str {
        let (Some(window), Some((text, clause)), Some((row, _))) =
            (self.candidates, self.composing.clone(), self.marked_row())
        else {
            return "missing";
        };
        let unit = row.size.width / utf16(&text) as f32;
        let beside = |units: usize| {
            (window.left() - row.left() - unit * units as f32).abs() < unit / 2.
                && (window.top() - row.top()).abs() < px(2.)
        };
        if beside(clause.start) {
            "clause"
        } else if beside(0) {
            "cursor"
        } else if beside(utf16(&text)) {
            "end"
        } else {
            "elsewhere"
        }
    }

    /// Whether the marked text goes on right where the prompt ends.
    pub(super) fn marked_at_the_prompt(&mut self) -> bool {
        let Some((row, _)) = self.marked_row() else {
            return false;
        };
        let (grid, cell, lines) = self.app(|this, _, _| {
            let geometry = this.terminal.geometry;
            (
                geometry.grid,
                size(px(geometry.cell_width), px(geometry.cell_height)),
                this.terminal.live.surface.clone(),
            )
        });
        let Some(surface) = lines else { return false };
        let width = usize::from(surface.frame.width);
        // The prompt is the last row with text in it.
        let filled = |cell: &sheprd_client::protocol::CellData| !cell.symbol.trim().is_empty();
        let rows: Vec<_> = surface.frame.cells.chunks(width).collect();
        let Some(last) = rows.iter().rposition(|row| row.iter().any(filled)) else {
            return false;
        };
        let end = rows[last].iter().rposition(filled).unwrap_or(0) + 2;
        let at = grid.origin + point(cell.width * end as f32, cell.height * last as f32);
        (row.left() - at.x).abs() < cell.width && (row.top() - at.y).abs() < cell.height / 2.
    }

    /// Where the session's card or its pill is.
    fn card(&mut self) -> Option<Bounds<Pixels>> {
        ["device-check-card", "device-check-pill"]
            .into_iter()
            .find_map(|card| self.cx.debug_bounds(card))
    }

    /// The text of the pane with the focus, or of the popup over it, one line a
    /// row, as it was drawn last. A row under the session's card is not seen.
    pub(super) fn rows(&mut self) -> Vec<String> {
        let card = self.card();
        self.app(|this, _, _| {
            let geometry = this.terminal.geometry;
            let covered = |row: u16| {
                let top = geometry.grid.top() + px(geometry.cell_height * f32::from(row));
                let bottom = top + px(geometry.cell_height);
                card.is_some_and(|card| card.top() < bottom && card.bottom() > top)
            };
            let Some((_, surface)) = this.terminal.coherent_frame() else {
                return Vec::new();
            };
            let (frame, area) = match &surface.popup {
                Some(popup) => (&popup.frame, None),
                None => {
                    let pane = surface.panes.iter().find(|pane| pane.focused);
                    (&surface.frame, pane.map(|pane| pane.inner_rect))
                }
            };
            let (left, top, width, height) = area.map_or((0, 0, frame.width, frame.height), |r| {
                (r.x, r.y, r.width, r.height)
            });
            (top..top + height)
                .map(|row| {
                    if area.is_some() && covered(row) {
                        return String::new();
                    }
                    let from = usize::from(row) * usize::from(frame.width) + usize::from(left);
                    let cells = frame.cells.get(from..from + usize::from(width));
                    let mut text = String::new();
                    let mut skip = 0;
                    for cell in cells.unwrap_or_default() {
                        // A wide character covers the cell behind it.
                        if skip > 0 {
                            skip -= 1;
                            continue;
                        }
                        text.push_str(&cell.symbol);
                        skip = cell.symbol.width().saturating_sub(1);
                    }
                    text.trim_end().to_owned()
                })
                .collect()
        })
    }

    /// The last row with text: the prompt, while a shell waits.
    pub(super) fn last_row(&mut self) -> String {
        let rows = self.rows();
        let last = rows.into_iter().rev().find(|row| !row.is_empty());
        last.unwrap_or_default()
    }

    pub(super) fn count_rows(&mut self, is: impl Fn(&str) -> bool) -> usize {
        self.rows().iter().filter(|row| is(row)).count()
    }
}
