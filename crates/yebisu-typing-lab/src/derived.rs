//! What the screen would have shown between two keys that the server
//! answered at once.
//!
//! It comes from the server's screen after the group and from the keys, never
//! from an engine. Only the simplest case is worked out: if everything typed
//! after a key is plain text, stands right before the caret in one row, and
//! nothing follows the caret, then the screen after that key is the last one
//! without those characters.

use crate::{
    caret::{Caret, Line},
    screens::{BLANK, Cell, Row, State, Timeline},
    session::Typed,
};
use std::sync::Arc;
use unicode_width::UnicodeWidthChar;
use yebisu_predict::{Key, Style};

/// The screen after each of a group's `keys`, where it can be known. The last
/// key's is the server's own, `after`, and is not repeated.
pub fn derive(timeline: &Timeline, after: &State, keys: &[Typed]) -> Vec<Option<State>> {
    let mut states: Vec<Option<State>> = keys.iter().map(|_| None).collect();
    let Some((row, caret)) = after.line() else {
        return states;
    };
    let line = Line::new(&row.cells, caret);
    let mut x = usize::from(caret.x);
    if (x..row.cells.len()).any(|x| line.look(x) != BLANK) {
        return states;
    }
    for index in (1..keys.len()).rev() {
        let Some(Key::Text(text)) = &keys[index].key else {
            break;
        };
        let Some(start) = removed(timeline, row, x, text) else {
            break;
        };
        x = start;
        states[index - 1] = cut(after, caret, row, x);
    }
    states
}

/// Where `text` begins when it stands right before column `end`.
fn removed(timeline: &Timeline, row: &Row, end: usize, text: &str) -> Option<usize> {
    let mut x = end;
    for c in text.chars().rev() {
        x = x.checked_sub(c.width().filter(|width| *width > 0)?)?;
        let cell = row.cells.get(x)?;
        let look = timeline.symbols.look(c.encode_utf8(&mut [0; 4]));
        if cell.look != look || cell.spacer {
            return None;
        }
    }
    Some(x)
}

/// `after` with its caret's row empty from column `x`, where the caret is.
fn cut(after: &State, caret: Caret, row: &Row, x: usize) -> Option<State> {
    let blank = Cell {
        symbol: BLANK,
        look: BLANK,
        style: Style::default(),
        spacer: false,
    };
    let mut cells = row.cells.to_vec();
    cells.get_mut(x..)?.fill(blank);
    let mut state = after.clone();
    *state.rows.get_mut(usize::from(caret.y))? = Arc::new(Row::new(cells));
    state.caret = Some(Caret {
        x: u16::try_from(x).ok()?,
        ..caret
    });
    Some(state)
}

#[cfg(test)]
#[path = "derived_tests.rs"]
mod tests;
