//! Where a text of the session stands on the terminal that was painted last, for the
//! acts that touch or select it without a hand, and which row the keyboard leaves
//! free. Only on a practice host.
use super::{canvas, state, with};
use crate::device_check::practice;
use gpui::{Pixels, Point};
use yebisu_check::event::Placement;

/// Column and row of a cell on the painted grid, as the app counts them.
type Cell = (u16, u16);

/// The first and the last cell of `text`, whose lines stand one below the other,
/// wrapped or not. The lowest place counts: it was printed last.
pub(crate) fn cells_of(text: &str) -> Option<(Cell, Cell)> {
    with(|state| {
        let painted = state.canvas.practice()?;
        painted.panes().into_iter().find_map(|pane| {
            let (mut all, mut places) = (String::new(), Vec::new());
            for (row, (read, columns)) in pane.rows {
                let read = read.trim_end();
                for (at, _) in read.char_indices() {
                    places.push((all.len() + at, (pane.x + columns.get(at)?, row)));
                }
                all.push_str(read);
            }
            let wanted: String = text.lines().map(str::trim_end).collect();
            let from = (!wanted.is_empty()).then(|| all.rfind(&wanted))??;
            let cell = |byte: usize| {
                let found = places.iter().rev().find(|(at, _)| *at <= byte);
                found.map(|(_, cell)| *cell)
            };
            Some((cell(from)?, cell(from + wanted.len() - 1)?))
        })
    })?
}

/// The middle of the first cells of the practice page's address that was printed
/// last, in the app's own points.
pub(crate) fn place_of_address() -> Option<Point<Pixels>> {
    let (from, _) = [practice::PAGES, practice::PAGE_LABEL]
        .into_iter()
        .find_map(cells_of)?;
    with(|state| {
        let painted = state.canvas.practice()?;
        Some(painted.bounds(from)?.center())
    })?
}

/// The row of the pane in front, counted from its first one, that a software
/// keyboard leaves free nearest to it: above it, or below one that floats in the
/// first `room` rows, which the edit bar needs.
pub(crate) fn row_beside_keyboard(room: u16) -> Option<u16> {
    with(|state| {
        let (placement, keyboard) = state.keyboard_place()?;
        if placement == Placement::Hidden || keyboard.is_empty() {
            return None;
        }
        let painted = state.canvas.practice()?;
        let pane = painted.front()?;
        let scale = state.scale;
        let edges = |row: u16| {
            let cell = painted.bounds((pane.x, pane.y + row))?;
            Some((
                f32::from(cell.top()) * scale,
                f32::from(cell.bottom()) * scale,
            ))
        };
        let above = (room..pane.height)
            .rev()
            .find(|row| edges(*row).is_some_and(|(_, bottom)| bottom <= keyboard.y));
        above.or_else(|| {
            (room..pane.height)
                .find(|row| edges(*row).is_some_and(|(top, _)| top >= keyboard.bottom()))
        })
    })?
}

/// Whether yebisu stopped waiting for the host of `terminal`.
pub(crate) fn gave_up(terminal: &crate::terminal_view::TerminalView) -> bool {
    state::link_state(terminal) == yebisu_check::event::LinkState::Disconnected
}

/// A row as it reads, and the column that each of its bytes stands in.
pub(super) type Row = (u16, (String, Vec<u16>));

/// A pane of the painted surface.
pub(super) struct Pane {
    pub(super) x: u16,
    pub(super) rows: Vec<Row>,
}

/// Where the pane in front is on the painted grid.
pub(super) struct Front {
    pub(super) x: u16,
    pub(super) y: u16,
    pub(super) height: u16,
}

impl canvas::Painted {
    fn panes(&self) -> Vec<Pane> {
        let areas = self.areas().into_iter();
        areas
            .map(|(_, cells, width, area)| Pane {
                x: area.x,
                rows: (area.y..area.y.saturating_add(area.height))
                    .map(|row| (row, canvas::read(canvas::row_of(cells, width, area, row))))
                    .collect(),
            })
            .collect()
    }

    fn front(&self) -> Option<Front> {
        let areas = self.areas();
        let wanted = self.pane.as_deref();
        let (.., area) = match areas.as_slice() {
            [one] => one,
            all => all.iter().find(|(pane, ..)| Some(*pane) == wanted)?,
        };
        Some(Front {
            x: area.x,
            y: area.y,
            height: area.height,
        })
    }

    fn bounds(&self, cell: Cell) -> Option<gpui::Bounds<Pixels>> {
        self.geometry.cell_bounds(&self.surface, cell)
    }
}
