//! What the user sees: a confirmed screen with the guess drawn over it, and
//! how that compares with one of the server's screens.

use crate::{
    caret::{Caret, Line, suggested},
    screens::{BLANK, Cell, State, Timeline},
};
use sheprd_terminal::SOFT_WRAP;
use yebisu_predict::{Overlay, Style};

/// One guessed cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub x: usize,
    pub y: i32,
    pub look: u32,
    /// The first character of the symbol, for messages.
    pub first: char,
    pub style: Style,
    pub width: u8,
    pub unconfirmed: bool,
}

/// The view at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// The confirmed screen under the guess.
    pub base: usize,
    pub guessing: bool,
    pub cells: Vec<Drawn>,
    /// The guessed caret.
    pub guessed: Option<(u16, u16)>,
}

/// A guessed cell that is not in the truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrongCell {
    pub cell: Drawn,
    /// What the truth has there.
    pub want: u32,
}

impl Shown {
    pub fn set(&mut self, base: usize, overlay: Option<&Overlay>, timeline: &Timeline) {
        self.base = base;
        self.guessing = overlay.is_some();
        self.cells.clear();
        self.guessed = overlay.and_then(|overlay| overlay.caret);
        let cells = overlay.into_iter().flat_map(|overlay| &overlay.cells);
        self.cells.extend(cells.map(|cell| Drawn {
            x: usize::from(cell.x),
            y: i32::from(cell.y),
            look: timeline.symbols.look(&cell.symbol),
            first: cell.symbol.chars().next().unwrap_or(' '),
            style: cell.style,
            width: cell.width,
            unconfirmed: cell.unconfirmed,
        }));
    }

    pub fn caret(&self, timeline: &Timeline) -> Option<Caret> {
        let under = timeline.state(self.base).caret;
        match self.guessed {
            Some((x, y)) => Some(Caret {
                x,
                y,
                hardware: under.is_none_or(|caret| caret.hardware),
            }),
            None => under,
        }
    }

    /// The row the caret is on, as it is shown.
    pub fn row(&self, timeline: &Timeline, y: i32) -> Option<Vec<Cell>> {
        let mut row = timeline.state(self.base).row(y)?.cells.to_vec();
        for drawn in self.cells.iter().filter(|cell| cell.y == y) {
            let new = |look, spacer| Cell {
                symbol: look,
                look,
                style: drawn.style,
                spacer,
            };
            if let Some(cell) = row.get_mut(drawn.x) {
                *cell = new(drawn.look, false);
            }
            if drawn.width == 2
                && let Some(cell) = row.get_mut(drawn.x + 1)
            {
                *cell = new(BLANK, true);
            }
        }
        Some(row)
    }

    /// Whether the caret's column, its row and every guessed cell are those
    /// of `truth`.
    pub fn equals(&self, timeline: &Timeline, truth: &State) -> bool {
        let (Some(caret), Some(want)) = (self.caret(timeline), truth.caret) else {
            return false;
        };
        if caret.x != want.x {
            return false;
        }
        let (Some(row), Some(line)) = (self.row(timeline, i32::from(caret.y)), truth.caret_line())
        else {
            return false;
        };
        let down = i32::from(want.y) - i32::from(caret.y);
        Line::new(&row, caret).same(&line) && self.wrong_at(truth, down).next().is_none()
    }

    /// Whether a suggestion after the caret is not the truth's. Not an
    /// error, but the user can see it.
    pub fn stale_suggestion(&self, timeline: &Timeline, truth: &State) -> bool {
        let (Some(caret), Some(line)) = (self.caret(timeline), truth.caret_line()) else {
            return false;
        };
        let Some(row) = self.row(timeline, i32::from(caret.y)) else {
            return false;
        };
        let shown = Line::new(&row, caret);
        (usize::from(caret.x)..row.len()).any(|x| shown.raw(x) != line.raw(x))
    }

    /// Whether the caret and what is left of it are those of `state`.
    pub fn caret_fits(&self, timeline: &Timeline, state: &State) -> bool {
        let (Some(caret), Some((want, at))) = (self.caret(timeline), state.line()) else {
            return false;
        };
        let x = usize::from(caret.x);
        caret.x == at.x
            && self
                .row(timeline, i32::from(caret.y))
                .is_some_and(|row| (0..x).all(|x| look(&row, x) == look(&want.cells, x)))
    }

    /// The guessed cells that `state` does not have, when the view's rows are
    /// `down` rows further up than the state's. Rows that left the screen
    /// cannot be judged.
    pub fn wrong_at<'a>(
        &'a self,
        state: &'a State,
        down: i32,
    ) -> impl Iterator<Item = WrongCell> + 'a {
        let line = state.caret_line();
        let typed = line.map_or(0, |line| line.typed());
        self.cells.iter().filter_map(move |cell| {
            let y = cell.y + down;
            let want = state.row(y)?.cells.get(cell.x)?;
            let caret = state.caret.map_or(i32::MAX, |caret| i32::from(caret.y));
            let fits = want.look == cell.look
                || (cell.look == BLANK
                    && if y == caret {
                        line.is_some_and(|line| line.is_suggestion(cell.x))
                    } else {
                        y > caret && suggested(want.style, typed)
                    });
            (!fits).then_some(WrongCell {
                cell: *cell,
                want: want.look,
            })
        })
    }

    /// How many guessed cells look different from `state` as it stands.
    pub fn wrong_cells_at(&self, state: &State, down: i32) -> usize {
        self.cells
            .iter()
            .filter(|cell| {
                state
                    .row(cell.y + down)
                    .and_then(|row| row.cells.get(cell.x))
                    .is_none_or(|want| want.look != cell.look)
            })
            .count()
    }

    /// The guessed cells that are wrong against the closest of `states`; none
    /// when one of them has every guessed cell.
    ///
    /// Rows are matched by the caret, by the caret under the guess, and as
    /// they are: a box that moved and a line that wrapped are both right.
    pub fn wrong(&self, timeline: &Timeline, states: &[usize]) -> Vec<WrongCell> {
        if self.cells.is_empty() {
            return Vec::new();
        }
        let shown = self.caret(timeline).map(|caret| i32::from(caret.y));
        let under = timeline
            .state(self.base)
            .caret
            .map(|caret| i32::from(caret.y));
        let mut best: Option<Vec<WrongCell>> = None;
        for &index in states {
            let state = timeline.state(index);
            let to = state.caret.map(|caret| i32::from(caret.y));
            let shift = |from: Option<i32>| Some(to? - from?);
            let mut tried = [None; 3];
            for (slot, down) in [Some(0), shift(shown), shift(under)]
                .into_iter()
                .enumerate()
            {
                let Some(down) = down else { continue };
                if tried.contains(&Some(down)) {
                    continue;
                }
                tried[slot] = Some(down);
                let wrong: Vec<WrongCell> = self.wrong_at(state, down).collect();
                if wrong.is_empty() {
                    return wrong;
                }
                if best.as_ref().is_none_or(|best| wrong.len() < best.len()) {
                    best = Some(wrong);
                }
            }
        }
        best.unwrap_or_default()
    }

    /// The whole screen as `hc read` gives it: right-trimmed lines, where a
    /// line the terminal wrapped is one, without the empty ones at the end.
    pub fn lines(&self, timeline: &Timeline) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut open = String::new();
        for y in 0..i32::from(timeline.rows) {
            let row = self.row(timeline, y).unwrap_or_default();
            open.push_str(&whole_text(timeline, &row));
            let wraps = row
                .last()
                .is_some_and(|cell| cell.style.modifier & SOFT_WRAP != 0);
            if !wraps {
                lines.push(std::mem::take(&mut open).trim_end().to_owned());
            }
        }
        lines.push(open.trim_end().to_owned());
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    }
}

fn whole_text(timeline: &Timeline, cells: &[Cell]) -> String {
    cells
        .iter()
        .filter(|cell| !cell.spacer)
        .map(|cell| timeline.symbols.text(cell.symbol))
        .collect()
}

/// Cells as text, right-trimmed.
pub fn line_text(timeline: &Timeline, cells: &[Cell]) -> String {
    whole_text(timeline, cells).trim_end().to_owned()
}

fn look(cells: &[Cell], x: usize) -> u32 {
    cells.get(x).map_or(BLANK, |cell| cell.look)
}

#[cfg(test)]
#[path = "shown_tests.rs"]
mod tests;
