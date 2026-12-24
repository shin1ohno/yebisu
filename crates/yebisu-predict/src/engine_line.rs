//! The engine's part for shells, line editors and the questions of commands.
//! Three rules keep a password off the screen, whatever `trust.rs` says of
//! the prompt:
//!
//! - a key is drawn only on a line that was on the screen when it was
//!   pressed; one typed ahead of its prompt waits for the server;
//! - a submit is over only when the screen proves it;
//! - only the echo of a key typed on this very line proves that it echoes.

use super::{Engine, Lock, Pending};
use crate::{
    Key, Named, Style,
    apply::{State, apply},
    draw,
    field::{Found, Wrap},
    grid::{Caret, CaretKind},
    learn::{Edit, Prompt, insert_mode, leaves_line},
    line::{Glyph, Line},
    shell::{self, Editor},
    trust::{self, Trust},
};
use std::time::Duration;

/// A key that ends the line. Escape does not: it changes what the letters
/// after it mean.
fn submits(pending: &Pending) -> bool {
    leaves_line(&pending.key)
        && !matches!(pending.key, Key::Named(Named::Esc, _))
        // Control-D inside a line deletes.
        && !matches!(pending.edit, Some(Edit::Delete))
}

/// A character whose echo proves that typing shows. A mask or a blank could
/// be there for any key.
fn telling(key: &Key) -> bool {
    matches!(key, Key::Text(text)
        if text.chars().any(|c| !c.is_whitespace() && !trust::mask(c)))
}

fn same_text(one: &[Glyph], other: &[Glyph]) -> bool {
    one.len() == other.len() && one.iter().zip(other).all(|(a, b)| a.sym == b.sym)
}

impl Engine {
    /// Whether the rules here decide about the caret's line.
    pub(super) fn governs(&self, wrap: Wrap) -> bool {
        !matches!(wrap, Wrap::Box(_))
            && self.front.governs()
            && !(self.front.alternate.is_none()
                && self.front.bracketed != Some(false)
                && self.grid.caret.is_some_and(|c| insert_mode(&self.grid, c.y)))
    }

    /// The same for the line that is locked.
    pub(super) fn on_line(&self) -> bool {
        self.lock
            .as_ref()
            .is_some_and(|lock| self.governs(lock.field.wrap))
    }

    pub(super) fn editor(&self) -> Option<Editor> {
        Editor::named(self.front.name()?, self.front.bracketed)
    }

    /// Whether the outcome of `key` is known for the locked line.
    pub(super) fn knows(&self, key: &Key) -> bool {
        self.on_line() && self.editor().is_some_and(|editor| editor.knows(key))
    }

    /// What `key` does to `state` on the locked line.
    pub(super) fn pressed_in_line(
        &self,
        state: &State,
        key: &Key,
        style: Style,
    ) -> (Option<Edit>, Option<State>) {
        match self.editor().filter(|_| self.on_line()) {
            Some(editor) => shell::press(editor, state, key, style, self.whole()),
            None => apply(state, key, style),
        }
    }

    /// The locked line is known from its first character on.
    fn whole(&self) -> bool {
        self.lock.as_ref().is_some_and(|lock| {
            lock.prompt
                .trust
                .is_some_and(|trust| trust >= Trust::Memory)
        })
    }

    /// Whether a key pressed now goes to the line on the screen.
    pub(super) fn sees_line(&self) -> bool {
        self.lock.as_ref().is_some_and(|lock| !lock.gone) && !self.pending.iter().any(submits)
    }

    /// Escape may leave a mode in which typing shows.
    pub(super) fn escaped(&mut self, key: &Key) {
        if matches!(key, Key::Named(Named::Esc, _))
            && self.on_line()
            && let Some(lock) = &mut self.lock
        {
            lock.proven = false;
            lock.prompt.trust = lock.prompt.trust.map(|trust| trust.min(Trust::Echo));
        }
    }

    pub(super) fn judge(&mut self, caret: Caret, line: &Line) -> Prompt {
        let hardware = caret.kind == CaretKind::Hardware;
        trust::judge(&mut self.front, &self.grid, line, caret.y, hardware)
    }

    /// The program's name came late: the prompt means something else now.
    pub(super) fn rejudge(&mut self) {
        let Some(caret) = self.grid.caret.filter(|_| self.on_line()) else {
            return;
        };
        let Some(line) = self.lock.as_ref().map(|lock| lock.base.line.clone()) else {
            return;
        };
        let prompt = self.judge(caret, &line);
        if let Some(lock) = &mut self.lock {
            lock.prompt = prompt;
        }
    }

    /// Whether the locked line may be drawn on.
    pub(super) fn trusted(&self, lock: &Lock) -> bool {
        let id = lock.prompt.id;
        match lock.prompt.trust {
            None => lock.proven || lock.prompt.trusted && self.learned.echoes(id),
            Some(_) if lock.gone => false,
            Some(Trust::Never) => false,
            Some(Trust::Echo) => lock.proven,
            Some(Trust::Memory) => lock.proven || self.learned.echoes(id),
            Some(Trust::Known) => lock.proven || !self.learned.is_mute(id),
        }
    }

    /// Whether the echo of `pending` proves that this line shows typing.
    pub(super) fn proves(&self, now: Duration, pending: &Pending) -> bool {
        !self.on_line()
            || pending.seen && telling(&pending.key) && pending.at + self.rtt.least() * 3 / 4 <= now
    }

    /// The submit at `at` was taken: the line editor stopped reading since,
    /// or its line stands above the caret, or it is overdue and what stands
    /// on the line cannot be from before it.
    fn taken(&self, now: Duration, at: usize, found: &Found, floor: Option<usize>) -> bool {
        if self.left || self.submitted() {
            return true;
        }
        let Some(pending) = self.pending.get(at) else {
            return false;
        };
        let sent = match at.checked_sub(1) {
            None => self.lock.as_ref().map(|lock| &lock.base),
            Some(before) => self.pending.get(before).and_then(|p| p.state.as_ref()),
        };
        // Nothing was typed, so no program was started that could ask.
        let bare = sent.is_some_and(|sent| sent.line.glyphs.len() <= sent.line.floor);
        let moved = self
            .lock
            .as_ref()
            .is_some_and(|lock| lock.caret.y != found.field.top);
        if bare && moved {
            return true;
        }
        if self.settled(pending).is_none_or(|due| due > now) {
            return false;
        }
        let Some(floor) = floor else {
            return true;
        };
        let rest = found.line.glyphs.get(floor..).unwrap_or_default();
        let empty = |glyphs: &[Glyph]| glyphs.iter().all(|glyph| glyph.sym.blank());
        match sent {
            Some(_) if bare => true,
            _ if empty(rest) => {
                self.lock
                    .as_ref()
                    .is_some_and(|lock| !same_text(&lock.base.line.glyphs, &found.line.glyphs))
            }
            Some(sent) => {
                !same_text(&sent.line.glyphs, &found.line.glyphs)
                    && self
                        .typed_since(at + 1, self.pending.len(), &found.line, true)
                        .is_some_and(|(_, start)| start == floor)
            }
            None => false,
        }
    }

    /// The most of the pending keys from `start` up to `until` whose text
    /// stands around the caret, and where it begins. `alone`: nothing stands
    /// behind it.
    fn typed_since(
        &self,
        start: usize,
        until: usize,
        line: &Line,
        alone: bool,
    ) -> Option<(usize, usize)> {
        let mut state = State::default();
        let mut best = None;
        for count in start + 1..=until {
            let key = &self.pending.get(count - 1)?.key;
            let editor = self.editor().unwrap_or(Editor::Bash);
            let Some(next) = shell::press(editor, &state, key, Style::default(), true).1 else {
                break;
            };
            state = next;
            let typed = &state.line;
            let fits = line
                .caret
                .checked_sub(typed.caret)
                .filter(|from| !alone || from + typed.glyphs.len() == line.glyphs.len())
                .filter(|&from| {
                    line.glyphs
                        .get(from..from + typed.glyphs.len())
                        .is_some_and(|shown| same_text(shown, &typed.glyphs))
                });
            if let Some(from) = fits.filter(|_| !typed.glyphs.is_empty()) {
                best = Some((count, from));
            }
        }
        best
    }

    /// The locked line's prompt, if it still stands before the caret.
    fn same_line(&self, found: &Found) -> Option<usize> {
        let lock = self.lock.as_ref()?;
        let line = &lock.base.line;
        let floor = line.floor;
        let before = |line: &Line| line.glyphs.get(..floor).map(<[Glyph]>::to_vec);
        (floor <= found.line.caret
            && (floor > 0 || found.field.top == lock.field.top)
            && same_text(&before(line)?, &before(&found.line)?))
        .then_some(floor)
    }

    /// Finds the line again on a screen that fits no guess, and how many of
    /// the pending keys it contains. `fresh`: the screen has just come and
    /// may be half drawn. `turned`: another program reads now.
    pub(super) fn relock_line(
        &mut self,
        now: Duration,
        found: Found,
        caret: Caret,
        fresh: bool,
        turned: bool,
    ) {
        let newest = self.newest_contained(now);
        let submit = self.pending.iter().position(submits);
        let floor = self.same_line(&found).filter(|_| !turned);
        if let Some(at) = submit
            && at < newest
            && self.taken(now, at, &found, floor)
        {
            if self.submitted() {
                self.credit(now, at + 1);
            }
            self.pending.drain(..=at);
            self.left = false;
            self.new_line(found, caret, newest - at - 1);
            return;
        }
        let until = submit.unwrap_or(self.pending.len());
        let Some(floor) = floor else {
            let typed = self.typed_since(0, until.min(newest), &found.line, true);
            let known = typed.is_some() && self.front.editing();
            if turned || known || !fresh || self.pending.is_empty() || self.lock.is_none() {
                self.new_line(found, caret, newest);
            }
            return;
        };
        let Some(lock) = &self.lock else {
            return;
        };
        let was = &lock.base.line;
        let untouched = was.glyphs.len() <= floor;
        let changed = was.caret != found.line.caret || !same_text(&was.glyphs, &found.line.glyphs);
        let odd = (0..until).find(|&at| self.pending.get(at).is_some_and(|p| p.state.is_none()));
        if self.pending.iter().all(|pending| !pending.seen) && untouched && changed {
            // The prompt is still being drawn.
            self.new_line(found, caret, newest);
            return;
        }
        let Some(odd) = odd.filter(|&odd| odd < newest) else {
            if !fresh || self.pending.is_empty() {
                let shown = if changed { self.likely(until) } else { 0 };
                self.same_place(now, found, caret, floor, shown);
            }
            return;
        };
        if !changed {
            return;
        }
        match self.typed_since(odd + 1, until.min(newest), &found.line, false) {
            Some((count, _)) => self.same_place(now, found, caret, floor, count),
            None if !fresh || self.at_once(odd) => {
                self.same_place(now, found, caret, floor, odd + 1);
            }
            None => {}
        }
    }

    /// Keys whose whole answer comes in one piece.
    fn at_once(&self, at: usize) -> bool {
        self.pending.get(at).is_some_and(|pending| {
            matches!(pending.key, Key::Named(Named::Up | Named::Down, _))
                || matches!(pending.key, Key::Chord(c, mods) if mods.ctrl && "npryt_/".contains(c))
        })
    }

    /// How many of the first `until` keys the last screen should contain.
    fn likely(&self, until: usize) -> usize {
        let trip = self.rtt.least() + Duration::from_millis(5);
        self.pending
            .iter()
            .take(until)
            .take_while(|pending| pending.at + trip <= self.heard)
            .count()
    }

    /// The caret stands on a line that was not there before.
    fn new_line(&mut self, mut found: Found, caret: Caret, newest: usize) {
        for pending in &mut self.pending {
            pending.seen = false;
        }
        let submit = self.pending.iter().position(submits);
        let until = submit.unwrap_or(self.pending.len()).min(newest);
        let typed = self.typed_since(0, until, &found.line, true);
        let (count, floor) = typed.unwrap_or((0, found.line.caret));
        self.pending.drain(..count);
        found.line.floor = floor;
        self.lock_line(found, caret, false);
    }

    /// The line is the one that is locked, but its text is not as guessed.
    fn same_place(
        &mut self,
        now: Duration,
        mut found: Found,
        caret: Caret,
        floor: usize,
        count: usize,
    ) {
        let kept = self.front.editing() || (self.front.bracketed.is_none() && floor > 0);
        if !kept {
            for pending in &mut self.pending {
                pending.seen = false;
            }
        }
        if count > 0 {
            self.blame(count);
        }
        for pending in self.pending.drain(..count) {
            self.front.answer(pending.at);
            self.rtt.sample(now.saturating_sub(pending.at));
        }
        found.line.floor = floor;
        let proven = kept && self.lock.as_ref().is_some_and(|lock| lock.proven);
        self.lock_line(found, caret, proven);
    }

    fn lock_line(&mut self, found: Found, caret: Caret, proven: bool) {
        let prompt = self.judge(caret, &found.line);
        if self.front.bracketed != Some(false) {
            self.left = false;
        }
        self.lock = Some(Lock {
            field: found.field,
            base: State {
                line: found.line,
                ghost: found.ghost,
            },
            caret,
            prompt,
            proven,
            missed: None,
            gone: false,
        });
        self.replay();
        for at in 0..self.pending.len() {
            if self.pending.get(at).is_some_and(submits) {
                let copies = self.copies(at);
                if let Some(pending) = self.pending.get_mut(at) {
                    pending.copies = copies;
                }
            }
        }
    }

    /// Keys that the server has had for long enough, and that no screen
    /// showed. Leaves none of them, or the first one marked as kept.
    pub(super) fn swallowed_line(&mut self, now: Duration) {
        while self.expired(now) {
            let count = self.surely_contained(now).max(1);
            if let Some(shown) = self.shows_already(count) {
                self.confirm(now, shown, false);
                continue;
            }
            let Some(front) = self.pending.front() else {
                return;
            };
            if submits(front) {
                let place = self
                    .grid
                    .caret
                    .and_then(|caret| Some((crate::field::find(&self.grid, caret)?, caret)));
                let before = self.pending.len();
                if let Some((found, caret)) = place {
                    self.relock_line(now, found, caret, false, false);
                }
                if self.pending.len() == before
                    && let Some(front) = self.pending.front_mut()
                {
                    // Nothing says that it was taken: what follows it stays
                    // hidden until something does.
                    front.kept = true;
                }
                continue;
            }
            let unseen = matches!(front.key, Key::Text(_)) && front.seen;
            if let Some(lock) = self.lock.as_mut().filter(|_| unseen) {
                // Typing does not show here.
                lock.proven = false;
                self.learned.silent(lock.prompt.id);
            }
            self.blame(1);
            self.pending.pop_front();
            self.replay();
        }
    }

    /// How many of the first `count` keys the screen shows although it never
    /// changed for them: a key that found nothing to act on.
    fn shows_already(&self, count: usize) -> Option<usize> {
        let (lock, caret) = (self.lock.as_ref()?, self.grid.caret?);
        (1..=count).rev().find(|&count| {
            (0..count).all(|at| self.pending.get(at).is_some_and(|p| p.state.is_some()))
                && self
                    .pending
                    .get(count - 1)
                    .and_then(|pending| pending.state.as_ref())
                    .is_some_and(|state| draw::fit(&self.grid, caret, lock, &[state], true).is_some())
        })
    }
}
