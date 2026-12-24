//! The engine's part for less. Its last row is a prompt where letters are
//! commands, until `/` or `?` opens a line to type in. What a command does
//! to the text above is not guessed, but the row to type in is known.

use super::Engine;
use crate::{
    apply::State,
    field::{Field, Wrap, read},
    line::Line,
};
use std::time::Duration;

/// The row where less reads what to look for.
fn searches(line: &Line) -> bool {
    line.caret > 0
        && line
            .glyphs
            .first()
            .is_some_and(|glyph| matches!(glyph.sym.as_str(), "/" | "?"))
}

fn same(state: &State, line: &Line) -> bool {
    let (one, other) = (&state.line.glyphs, &line.glyphs);
    state.line.caret == line.caret
        && one.len() == other.len()
        && one.iter().zip(other).all(|(a, b)| a.sym == b.sym)
}

impl Engine {
    pub(super) fn pages(&self) -> bool {
        self.front.pages() && self.governs(Wrap::Char)
    }

    /// A screen of less: reads its last row again, whatever was guessed.
    pub(super) fn page(&mut self, now: Duration) {
        let Some(caret) = self.grid.caret else {
            return;
        };
        if caret.y + 1 != self.grid.rows {
            // The text is still being drawn.
            if let Some(lock) = &mut self.lock {
                lock.gone = true;
            }
            return;
        }
        let row = Field {
            top: caret.y,
            left: 0,
            cont: 0,
            right: self.grid.cols,
            wrap: Wrap::Char,
        };
        let Some(mut found) = read(&self.grid, caret, row, caret.y) else {
            return;
        };
        let typing = searches(&found.line);
        let state = |at: usize| self.pending.get(at).and_then(|p| p.state.as_ref());
        let fits = (0..self.newest_contained(now))
            .find(|&at| typing && state(at).is_some_and(|state| same(state, &found.line)));
        let still = self
            .lock
            .as_ref()
            .is_some_and(|lock| typing && same(&lock.base, &found.line));
        let count = match fits {
            _ if still => 0,
            Some(at) => at + 1,
            None => self.likely(self.pending.len()),
        };
        for pending in self.pending.drain(..count) {
            let took = now.saturating_sub(pending.at);
            self.front.answer(pending.at);
            self.rtt.sample(took);
            if pending.drawn && pending.whole {
                self.counters.confirm(took);
            }
        }
        found.line.floor = if typing { 1 } else { found.line.caret };
        self.lock_line(now, found, caret, true);
    }

    /// A key that changed nothing: a command at the end of the text.
    pub(super) fn skip_command(&mut self) {
        self.pending.pop_front();
        self.replay();
    }
}
