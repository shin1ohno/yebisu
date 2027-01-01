//! Selections other than cell by cell from the press to the pointer: a double
//! press takes the word or link under it, a triple press the whole line, and
//! a drag from either grows by the same unit. With Option a drag from a double
//! press goes cell by cell, from inside the word too, and one from a single
//! press drags out a block, the same columns on every row.
use crate::{
    app::Smoke,
    handoff::{Selection, cells},
    terminal::InputTarget,
    terminal_links::{pane_line_at, pane_link_at},
    terminal_painter::{Highlight, Tint},
};
use gpui::{Context, MouseButton, MouseDownEvent, MouseMoveEvent};
use sheprd_client::protocol::{CellData, PaneSurfaceFrame};
use std::{ops::Range, sync::Arc};

type Cell = (u16, u16);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shape {
    #[default]
    Cells,
    /// By word; the word pressed, which the selection always keeps.
    Words(Cell, Cell),
    /// The word of a double press with Option, until the pointer leaves the
    /// cell pressed: from there on it is cell by cell from that cell.
    Loose { word: (Cell, Cell), from: Cell },
    /// By line, with the line pressed.
    Lines(Cell, Cell),
    /// A block from this cell, for the selection that starts there.
    Block(Cell),
}

/// Whether `c` ends a word although it is printed, as Herdr has it: quotes,
/// brackets and the borders between columns. `:`, `/`, `=` and `$` do not, so
/// `localhost:3000` and `src/main.rs:12` are words.
fn separates(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|' | ',' | ';'
        )
        || ('\u{2500}'..='\u{259f}').contains(&c)
}

/// The cells of `row` in `columns`.
fn row_of<'a>(
    surface: &'a PaneSurfaceFrame,
    columns: &Range<u16>,
    row: u16,
) -> Option<&'a [CellData]> {
    let frame = surface
        .popup
        .as_ref()
        .map_or(&surface.frame, |popup| &popup.frame);
    let start = usize::from(row) * usize::from(frame.width);
    frame
        .cells
        .get(start + usize::from(columns.start)..start + usize::from(columns.end))
}

/// The index of the last cell with text.
fn last_text(cells: &[CellData]) -> Option<usize> {
    cells
        .iter()
        .rposition(|cell| !cell.symbol.chars().all(char::is_whitespace))
}

/// The indexes of the word at `hit` in one row, without the punctuation that
/// ends a sentence after it unless that was pressed.
fn word(cells: &[CellData], hit: usize) -> Option<Range<usize>> {
    let continuing = cells::continuations(cells);
    let first = |index: usize| {
        let source = (0..=index).rev().find(|&i| !continuing[i]).unwrap_or(index);
        cells[source].symbol.chars().next().unwrap_or(' ')
    };
    if hit >= cells.len() || separates(first(hit)) {
        return None;
    }
    let start = (0..hit)
        .rev()
        .take_while(|&i| !separates(first(i)))
        .last()
        .unwrap_or(hit);
    let mut end = (hit..cells.len())
        .take_while(|&i| !separates(first(i)))
        .last()
        .unwrap_or(hit)
        + 1;
    while end - 1 > hit && matches!(first(end - 1), '.' | ':' | '!' | '?') {
        end -= 1;
    }
    Some(start..end)
}

/// The word or link at `cell`: its first and last cell, or the cell alone.
fn word_at(surface: &PaneSurfaceFrame, (column, row): Cell, marked: bool) -> (Cell, Cell) {
    if let Some(link) = pane_link_at(surface, column, row, marked) {
        let last = link.rows().last().unwrap_or((row, column..column + 1));
        return (
            (link.columns.start, link.row),
            (last.1.end.saturating_sub(1), last.0),
        );
    }
    let columns = columns_at(surface, (column, row));
    row_of(surface, &columns, row)
        .and_then(|cells| word(cells, usize::from(column.checked_sub(columns.start)?)))
        // Indexes of a row fit `u16`, as its width does.
        .map(|found| {
            (
                (columns.start + found.start as u16, row),
                (columns.start + found.end as u16 - 1, row),
            )
        })
        .unwrap_or(((column, row), (column, row)))
}

/// The columns of the pane or popup at `cell`.
fn columns_at(surface: &PaneSurfaceFrame, (column, row): Cell) -> Range<u16> {
    match &surface.popup {
        Some(popup) => 0..popup.frame.width,
        None => pane_line_at(surface, column, row, false)
            .map_or(0..surface.frame.width, |(columns, _)| columns),
    }
}

/// The line at `cell`, over every row the terminal wrapped it to, up to its
/// last character.
fn line_at(surface: &PaneSurfaceFrame, cell: Cell, marked: bool) -> (Cell, Cell) {
    let columns = columns_at(surface, cell);
    let rows = pane_line_at(surface, cell.0, cell.1, marked).map_or(cell.1..=cell.1, |(_, r)| r);
    let last = *rows.end();
    let end = row_of(surface, &columns, last)
        .and_then(last_text)
        .map_or(columns.start, |index| columns.start + index as u16);
    ((columns.start, *rows.start()), (end, last))
}

impl Shape {
    /// What a double press (a word) or a triple one (a line) at `cell`
    /// selects: its first and last cell. `None` for a single press.
    pub(super) fn pressed(
        surface: &PaneSurfaceFrame,
        cell: Cell,
        clicks: usize,
        marked: bool,
    ) -> Option<(Self, Cell, Cell)> {
        let shape = match clicks {
            0 | 1 => return None,
            2 => Self::Words,
            _ => Self::Lines,
        };
        let (start, end) = shape(cell, cell).unit(surface, cell, marked)?;
        Some((shape(start, end), start, end))
    }

    fn unit(self, surface: &PaneSurfaceFrame, cell: Cell, marked: bool) -> Option<(Cell, Cell)> {
        match self {
            Self::Words(..) => Some(word_at(surface, cell, marked)),
            Self::Lines(..) => Some(line_at(surface, cell, marked)),
            Self::Cells | Self::Block(_) | Self::Loose { .. } => None,
        }
    }

    /// Whether `selection` is the block this describes.
    fn is_block(self, selection: &Selection) -> bool {
        self == Self::Block(selection.anchor)
    }

    /// Whether `surface` still shows `selection`, a wide character at a
    /// block's edge included. What else its rows show, such as the next pane,
    /// does not matter.
    pub(crate) fn shown_in(self, selection: &Selection, surface: &PaneSurfaceFrame) -> bool {
        let spans = if self.is_block(selection) {
            block(selection)
        } else {
            selection.surface_spans(surface)
        };
        let frame = surface
            .popup
            .as_ref()
            .map_or(&surface.frame, |popup| &popup.frame);
        selection.shown_at(frame, spans)
    }

    /// The cells drawn as selected.
    pub(crate) fn highlights(
        self,
        selection: &Selection,
        surface: &PaneSurfaceFrame,
    ) -> Vec<Highlight> {
        if self.is_block(selection) {
            Self::block_highlights(selection)
        } else {
            selection.surface_highlights(surface)
        }
    }

    pub(crate) fn block_highlights(selection: &Selection) -> Vec<Highlight> {
        block(selection)
            .into_iter()
            .map(|(row, columns)| Highlight {
                row,
                columns,
                tint: Tint::Selection,
            })
            .collect()
    }
}

/// The rows of a block and its columns on each, whole wide characters
/// included.
fn block(selection: &Selection) -> Vec<(u16, Range<u16>)> {
    let (a, b) = (selection.anchor, selection.end);
    let columns = a.0.min(b.0)..a.0.max(b.0).saturating_add(1).min(selection.frame.width);
    (a.1.min(b.1)..=a.1.max(b.1))
        .map(|row| {
            let start = usize::from(row) * usize::from(selection.frame.width);
            let cells = selection
                .frame
                .cells
                .get(start..start + usize::from(selection.frame.width))
                .unwrap_or_default();
            let continuing = cells::continuations(cells);
            let inside = |at: u16| continuing.get(usize::from(at)) == Some(&true);
            let mut columns = columns.clone();
            while columns.start > 0 && inside(columns.start) {
                columns.start -= 1;
            }
            while inside(columns.end) {
                columns.end += 1;
            }
            (row, columns)
        })
        .collect()
}

/// A block's text, a line for each row without the blanks that fill it up.
pub(crate) fn block_text(selection: &Selection) -> Option<String> {
    let mut text = String::new();
    for (index, (row, columns)) in block(selection).into_iter().enumerate() {
        if index > 0 {
            text.push('\n');
        }
        let start = usize::from(row) * usize::from(selection.frame.width);
        let cells = selection
            .frame
            .cells
            .get(start..start + usize::from(selection.frame.width))?;
        let line = text.len();
        let inside = usize::from(columns.start)..usize::from(columns.end);
        for (cell, continuing) in cells[inside.clone()]
            .iter()
            .zip(&cells::continuations(cells)[inside])
        {
            if !continuing {
                text.push_str(if cell.symbol.is_empty() {
                    " "
                } else {
                    &cell.symbol
                });
            }
        }
        text.truncate(line + text[line..].trim_end().len());
        if text.len() > crate::handoff::TEXT_LIMIT {
            return None;
        }
    }
    Some(text)
}

impl Smoke {
    /// After a press: what its click count or Option makes of the selection
    /// it started. One that started none left the last as it was.
    pub(super) fn shape_selection(&mut self, event: &MouseDownEvent) {
        let marked = self.terminal.core_mode;
        let (Some(selection), Some(surface)) =
            (&mut self.handoff.selection, &self.terminal.live.surface)
        else {
            return;
        };
        if !selection.dragging {
            return;
        }
        let cell = selection.anchor;
        let option = event.modifiers.alt && event.modifiers.number_of_modifiers() == 1;
        self.terminal.shape = match Shape::pressed(surface, cell, event.click_count, marked) {
            Some((shape, start, end)) => {
                (selection.anchor, selection.end) = (start, end);
                match shape {
                    Shape::Words(..) if option => Shape::Loose {
                        word: (start, end),
                        from: cell,
                    },
                    shape => shape,
                }
            }
            None if option => Shape::Block(cell),
            None => Shape::Cells,
        };
    }

    /// The pointer moved with a selection held: a word or a line grows to
    /// the word or line under it, and never loses the one pressed.
    pub(super) fn pointer_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        self.caret_moved(event.position);
        self.selection_move(event, cx);
        let shape = self.terminal.shape;
        if let Shape::Loose { word, from } = shape {
            self.loose_moved(event, word, from);
            return;
        }
        let (Shape::Words(first, last) | Shape::Lines(first, last)) = shape else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) || self.handoff.touch_owner.is_some() {
            return;
        }
        let marked = self.terminal.core_mode;
        let (Some(selection), Some(surface)) =
            (&mut self.handoff.selection, &self.terminal.live.surface)
        else {
            return;
        };
        let geometry = self.terminal.geometry;
        let Some(cell) = geometry.cell_at(surface, event.position, Some(first)) else {
            return;
        };
        if !selection.dragging {
            return;
        }
        let Some((start, end)) = shape.unit(surface, cell, marked) else {
            return;
        };
        let order = |cell: Cell| (cell.1, cell.0);
        (selection.anchor, selection.end) = if order(start) < order(first) {
            (last, start)
        } else {
            (first, end)
        };
        cx.notify();
    }

    fn loose_moved(&mut self, event: &MouseMoveEvent, word: (Cell, Cell), from: Cell) {
        let (Some(selection), Some(surface)) =
            (&mut self.handoff.selection, &self.terminal.live.surface)
        else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) || !selection.dragging {
            return;
        }
        let geometry = &self.terminal.geometry;
        let cell = geometry.cell_at(surface, event.position, Some(from));
        if let Some(cell) = cell.filter(|cell| *cell != from) {
            (selection.anchor, selection.end) = (from, cell);
            self.terminal.shape = Shape::Cells;
        } else {
            (selection.anchor, selection.end) = word;
        }
    }

    /// The first cell and the last with text of the popup, the pane an open
    /// edit menu belongs to, or the focused pane.
    pub(crate) fn shown_text(&self) -> Option<(Cell, Cell)> {
        let surface = self.terminal.live.surface.as_ref()?;
        let (columns, rows) = match (&surface.popup, &self.terminal.input.destination) {
            (Some(popup), _) => (0..popup.frame.width, 0..popup.frame.height),
            (None, Some(destination)) => surface
                .panes
                .iter()
                .find(|pane| match self.edit_menu.pressed_pane() {
                    Some(pressed) => pane.pane_id == pressed,
                    None => destination.target == InputTarget::Pane(pane.pane_id.clone()),
                })
                .map(|pane| pane.inner_rect)
                .map_or((0..surface.frame.width, 0..surface.frame.height), |rect| {
                    (rect.x..rect.x + rect.width, rect.y..rect.y + rect.height)
                }),
            (None, None) => return None,
        };
        let last = rows.clone().rev().find_map(|row| {
            let column = last_text(row_of(surface, &columns, row)?)?;
            Some((columns.start + column as u16, row))
        })?;
        Some(((columns.start, rows.start), last))
    }

    /// Select All: what the focused pane shows, with the edit bar and its
    /// Copy until something ends the selection.
    pub(crate) fn select_shown(&mut self, cx: &mut Context<Self>) {
        self.refresh_terminal_input();
        self.sync_handoff();
        let (Some((anchor, end)), Some(surface)) =
            (self.shown_text(), self.terminal.live.surface.clone())
        else {
            return;
        };
        let frame = surface
            .popup
            .as_ref()
            .map_or(&surface.frame, |popup| &popup.frame);
        self.terminal.shape = Shape::Cells;
        self.input_transition(|this| {
            this.handoff.cancel();
            this.terminal.input.detach();
            this.handoff.passive_highlight = false;
            this.handoff.selection = Some(Selection {
                frame: Arc::new(frame.clone()),
                anchor,
                end,
                dragging: false,
            });
        });
        cx.notify();
    }

    /// What Copy writes for `selection`.
    pub(crate) fn selection_text(
        &self,
        selection: &Selection,
        join_wrapped: bool,
    ) -> Option<String> {
        if self.terminal.shape.is_block(selection) {
            return block_text(selection);
        }
        selection.surface_text(self.terminal.live.surface.as_ref()?, join_wrapped)
    }
}

#[cfg(test)]
#[path = "selection_shape_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "selection_shape_review_tests.rs"]
mod review_tests;

#[cfg(test)]
#[path = "selection_loose_tests.rs"]
mod loose_tests;
