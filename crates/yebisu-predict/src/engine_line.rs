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
    field::{Found, Wrap, find},
    grid::{Caret, CaretKind},
    learn::{Edit, Prompt, insert_mode, leaves_line},
    line::{Glyph, Line},
    reader::find_line,
    shell::{self, Editor},
    trust::{self, Trust},
    unfinished::Open,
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
    /// The engine's own view in one line, without a character of what is
    /// typed or shown: for whoever looks for a fault.
    pub fn trace(&self) -> String {
        use std::fmt::Write as _;
        let mut told = String::new();
        if let Some(lock) = &self.lock {
            let _ = write!(
                told,
                "{:?} proven {} learned {} gone {} odd {} missed {} caret {} of {} floor {} row {}",
                lock.prompt.trust,
                lock.proven,
                self.learned.echoes(lock.prompt.id),
                lock.gone,
                lock.odd,
                lock.missed.is_some(),
                lock.base.line.caret,
                lock.base.line.glyphs.len(),
                lock.base.line.floor,
                lock.field.top,
            );
        }
        let _ = write!(
            told,
            " left {} open {} rtt {:?} due {:?}",
            self.left,
            self.front.open.is_open(),
            self.rtt.least(),
            self.deadline(),
        );
        if self.editor.is_on() {
            let _ = write!(told, " {}", self.editor.trace());
        }
        for pending in &self.pending {
            let kind = match &pending.key {
                Key::Text(_) => "text".to_owned(),
                Key::Named(name, _) => format!("{name:?}"),
                Key::Chord(..) => "chord".to_owned(),
                key => format!("{key:?}"),
            };
            let flags = [
                (pending.state.is_some(), "+"),
                (pending.drawn, " drawn"),
                (!pending.seen, " ahead"),
                (pending.kept, " kept"),
            ];
            let flags: String = flags
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, f)| *f)
                .collect();
            let _ = write!(told, " [{} {kind}{flags}]", pending.number);
        }
        told
    }
}

/// The screen does not tell blanks at the end of a line from none: what
/// stood behind the caret before still does.
fn restore_blanks(was: &Line, now: &mut Line) {
    let tail = |line: &Line| line.glyphs.get(line.caret..).map(<[Glyph]>::to_vec);
    let (Some(old), Some(new)) = (tail(was), tail(now)) else {
        return;
    };
    if let Some((kept, blanks)) = old.split_at_checked(new.len())
        && !new.is_empty()
        && same_text(kept, &new)
        && blanks.iter().all(|glyph| glyph.sym.blank())
    {
        now.glyphs.extend_from_slice(blanks);
    }
}

impl Engine {
    /// Whether the rules here decide about the caret's line.
    pub(super) fn governs(&self, wrap: Wrap) -> bool {
        !matches!(wrap, Wrap::Box(_))
            && self.front.governs()
            && !(self.front.alternate.is_none()
                && self.front.bracketed != Some(false)
                && self
                    .grid
                    .caret
                    .is_some_and(|c| insert_mode(&self.grid, c.y))
                && !self.divided())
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
        let Some(editor) = self.editor().filter(|_| self.on_line()) else {
            return apply(state, key, style);
        };
        let (edit, next) = shell::press(editor, state, key, style, self.whole());
        // What this editor calls a word is not known: another result would
        // look like that of two keys.
        let next = next.filter(|_| editor != Editor::Readline || editor.knows(key));
        // Python 3.13 itself garbles the rows below an edit.
        let garbles = editor == Editor::Pyrepl
            && !state.line.at_end()
            && next.as_ref().is_some_and(|next| {
                next.line.glyphs.len() != state.line.glyphs.len() && self.many_rows(&state.line)
            });
        (edit, next.filter(|_| !garbles))
    }

    /// Whether `line` takes more than one row of the locked field.
    fn many_rows(&self, line: &Line) -> bool {
        self.lock.as_ref().is_some_and(|lock| {
            let laid = lock.field.lay(line, self.grid.rows);
            laid.is_none_or(|laid| laid.end.1 > lock.field.top)
        })
    }

    /// The locked line is known from its first character on. What stood
    /// there before the first submit may be typed text.
    fn whole(&self) -> bool {
        self.lock.as_ref().is_some_and(|lock| {
            let line = &lock.base.line;
            let last = line.floor.checked_sub(1).and_then(|at| line.glyphs.get(at));
            let signed = || {
                let before = line.glyphs.iter().take(line.floor).rev();
                let last = before
                    .map(|glyph| glyph.sym.as_str())
                    .find(|sym| !sym.trim().is_empty());
                last.is_some_and(|sym| trust::sigil(sym).is_some())
            };
            (lock.prompt.trust >= Some(Trust::Memory) || self.front.editing() && signed())
                && last.is_some()
                && (self.front.submitted.is_some() || signed())
        })
    }

    /// Whether a key pressed now goes to the line on the screen.
    pub(super) fn sees_line(&self) -> bool {
        self.lock.as_ref().is_some_and(|lock| !lock.gone) && !self.pending.iter().any(submits)
    }

    /// A key that may change what the letters after it mean: from then on
    /// this line has to show one again.
    pub(super) fn escaped(&mut self, key: &Key) {
        if self.on_line()
            && shell::may_change_mode(key)
            && !self.knows(key)
            && let Some(lock) = &mut self.lock
        {
            lock.proven = false;
            lock.prompt.trust = lock.prompt.trust.map(|trust| trust.min(Trust::Echo));
            lock.odd = true;
        }
    }

    /// Another program reads now: what the line showed says nothing.
    pub(super) fn withdraw(&mut self) {
        let shown = self.lock.as_ref().is_some_and(|lock| self.trusted(lock));
        if let Some(lock) = &mut self.lock {
            lock.shown |= shown;
            lock.was = lock.was.or(lock.prompt.trust);
            lock.gone = true;
            lock.proven = false;
            lock.prompt.trust = lock.prompt.trust.and(Some(Trust::Never));
        }
    }

    /// The first of the pending keys that may not be drawn now. Behind a
    /// submit nothing of the line begins to show that did not before.
    pub(super) fn drawable(&self, shown: bool) -> usize {
        let submit = self.pending.iter().position(submits);
        self.pending
            .iter()
            .position(|pending| !pending.seen || submit.is_some() && !(pending.drawn && shown))
            .unwrap_or(self.pending.len())
    }

    /// What the prompt of `line` allows, on the screen since `born`.
    fn judge(&mut self, caret: Caret, line: &Line, born: Duration) -> Prompt {
        let hardware = caret.kind == CaretKind::Hardware;
        let mut prompt = trust::judge(&mut self.front, &self.grid, line, caret.y, hardware);
        let new = prompt.trust == Some(Trust::Memory)
            && self.front.untold()
            && !self.learned.echoes(prompt.id);
        if new && self.front.candidate == Some(prompt.id) {
            self.learned.echoed(prompt.id);
        } else if new && self.front.submitted.is_some_and(|at| at < born) {
            // A command may print what looks like a prompt, and the kernel
            // echo what is typed behind it.
            prompt.trust = Some(Trust::Never);
        }
        if self.front.untold() && self.front.asked {
            // It may ask with the very prompt of the shell.
            prompt.trust = prompt.trust.map(|trust| trust.min(Trust::Echo));
        }
        prompt
    }

    /// The program's name came late: the prompt means something else now.
    pub(super) fn rejudge(&mut self) {
        let Some(caret) = self.grid.caret.filter(|_| self.on_line()) else {
            return;
        };
        let lock = self.lock.as_ref();
        let Some((line, born)) = lock.map(|lock| (lock.base.line.clone(), lock.born)) else {
            return;
        };
        let mut prompt = self.judge(caret, &line, born);
        if let Some(lock) = &mut self.lock {
            if lock.own {
                prompt.trust = Some(Trust::Never);
            } else if lock.odd {
                prompt.trust = prompt.trust.map(|trust| trust.min(Trust::Echo));
            }
            lock.prompt = prompt;
        }
    }

    /// Whether the locked line may be drawn on.
    pub(super) fn trusted(&self, lock: &Lock) -> bool {
        let id = lock.prompt.id;
        match lock.prompt.trust {
            None => lock.proven || lock.prompt.trusted && self.learned.echoes(id),
            Some(_) if lock.gone || lock.owes > 0 => false,
            Some(Trust::Never) => false,
            Some(Trust::Echo) => lock.proven,
            Some(Trust::Memory) => lock.proven || self.learned.echoes(id),
            Some(Trust::Known) => lock.proven || !self.learned.is_mute(id),
        }
    }

    /// Whether the echo of `pending` proves that this line shows typing.
    pub(super) fn proves(&self, now: Duration, pending: &Pending) -> bool {
        self.in_box()
            || pending.seen && telling(&pending.key) && pending.at + self.rtt.least() * 3 / 4 <= now
    }

    /// The submit at `at` was taken: the line editor stopped reading since,
    /// or its line stands above the caret, or it is overdue and what stands
    /// on the line cannot be from before it.
    fn taken(&self, now: Duration, at: usize, found: &Found, floor: Option<usize>) -> bool {
        // The editor shows what was typed before it leaves the line, so with
        // a letter still missing it left for a submit from before.
        let shown = !self
            .pending
            .iter()
            .take(at)
            .any(|pending| matches!(pending.key, Key::Text(_)));
        if self.left && shown || self.submitted() {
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
        let overdue = pending.kept || self.settled(pending).is_some_and(|due| due <= now);
        if !overdue {
            return false;
        }
        let reads = self.front.editing();
        let Some(floor) = floor else {
            // An editor that still reads says so when it stops; if that was
            // missed, it has asked again. On an empty row nobody has asked
            // yet: that may be the end of the submit before this one.
            let empty = found.line.glyphs.iter().all(|glyph| glyph.sym.blank());
            return if reads {
                self.asks_again(found)
            } else {
                !empty
            };
        };
        let rest = found.line.glyphs.get(floor..).unwrap_or_default();
        let empty = |glyphs: &[Glyph]| glyphs.iter().all(|glyph| glyph.sym.blank());
        match sent {
            Some(_) if bare => !reads,
            _ if empty(rest) => self
                .lock
                .as_ref()
                .is_some_and(|lock| !same_text(&lock.base.line.glyphs, &found.line.glyphs)),
            Some(sent) => {
                !same_text(&sent.line.glyphs, &found.line.glyphs)
                    && self
                        .typed_since(at + 1, self.pending.len(), &found.line, true)
                        .is_some_and(|(_, start)| start == floor)
            }
            None => false,
        }
    }

    /// The caret stands behind a prompt that is known to show typing, and
    /// nothing else.
    fn asks_again(&self, found: &Found) -> bool {
        let line = &found.line;
        let hardware = matches!(
            self.grid.caret,
            Some(Caret {
                kind: CaretKind::Hardware,
                ..
            })
        );
        let mut front = self.front.clone();
        let row = found.field.top;
        let prompt = trust::judge(&mut front, &self.grid, line, row, hardware);
        line.glyphs.len() == line.caret
            && prompt.trust >= Some(Trust::Memory)
            && self.learned.echoes(prompt.id)
    }

    /// The most of the pending keys whose text stands before the caret. Keys
    /// that were typed ahead may have been read by a program without a word,
    /// so those before may be missing.
    fn behind_unread(&self, until: usize, line: &Line) -> Option<(usize, usize)> {
        let unread = self.pending.iter().take_while(|pending| !pending.seen);
        (0..=unread.count().min(until)).find_map(|start| self.typed_since(start, until, line, true))
    }

    /// The same where some key before was lost on the way, whatever it was:
    /// several letters in a row that were typed later tell that the program
    /// is done with it.
    fn caught_up(&self, newest: usize, line: &Line, sure: usize) -> Option<(usize, usize)> {
        let born = self.lock.as_ref().map_or(Duration::MAX, |lock| lock.born);
        (1..newest)
            .find_map(|start| self.typed_since(start, newest, line, true))
            .filter(|&(count, from)| {
                let letters = line.glyphs.len().saturating_sub(from);
                let first = self.pending.get(count.saturating_sub(letters));
                letters >= sure || first.is_some_and(|first| first.at >= born)
            })
    }

    /// The same behind the text that was there: the keys between, a submit
    /// too, did nothing. Letters that a completion adds may be the same by
    /// chance, so it takes several.
    fn went_on(&self, newest: usize, line: &Line) -> Option<usize> {
        (1..newest).find_map(|start| self.adds(start, newest, line, 3))
    }

    /// How many of the keys up to `until` make `line` of the locked one when
    /// those before `start` do nothing, with at least `letters` typed.
    fn adds(&self, start: usize, until: usize, line: &Line, letters: usize) -> Option<usize> {
        let editor = self.editor()?;
        let mut state = self.lock.as_ref()?.base.clone();
        let mut typed = 0;
        for count in start + 1..=until {
            let key = &self.pending.get(count - 1)?.key;
            state = shell::press(editor, &state, key, Style::default(), true).1?;
            typed += usize::from(matches!(key, Key::Text(_)));
            if typed >= letters
                && state.line.caret == line.caret
                && same_text(&state.line.glyphs, &line.glyphs)
            {
                return Some(count);
            }
        }
        None
    }

    /// Whether nobody can say what becomes of `pending`: what is typed while
    /// a command runs stays in the terminal for whoever reads next. Only an
    /// echo of a later key tells that it was read, never time.
    pub(super) fn may_be_read_later(&self, pending: &Pending) -> bool {
        self.on_line()
            && self.lock.as_ref().is_some_and(|lock| {
                lock.prompt.trust == Some(Trust::Never) || !pending.seen && pending.at < lock.born
            })
    }

    /// Follows whether the submitted line leaves the shell's syntax open.
    pub(super) fn leave_line(&mut self, at: usize) {
        let entered = self
            .pending
            .get(at)
            .is_some_and(|pending| matches!(pending.key, Key::Named(Named::Enter, _)));
        let sent = match at.checked_sub(1) {
            None => self.lock.as_ref().map(|lock| &lock.base),
            Some(before) => self.pending.get(before).and_then(|p| p.state.as_ref()),
        };
        let shell = matches!(self.editor(), Some(Editor::Bash | Editor::Zsh));
        let trusted = |lock: &Lock| lock.shown || self.trusted(lock);
        let trusted = self.lock.as_ref().is_some_and(trusted);
        let text = sent.map(|sent| {
            let line = &sent.line;
            let typed = line.glyphs.get(line.floor..).unwrap_or_default();
            typed
                .iter()
                .map(|glyph| glyph.sym.as_str())
                .collect::<String>()
        });
        let showed =
            |lock: &&Lock| lock.proven && text.as_ref().is_some_and(|text| !text.trim().is_empty());
        self.front.candidate = self.lock.as_ref().filter(showed).map(|lock| lock.prompt.id);
        // What a command was given is not a command: what the shell started
        // may go on asking.
        let own = self.lock.as_ref().is_some_and(|lock| {
            lock.was.or(lock.prompt.trust) >= Some(Trust::Memory)
                || (lock.shown || lock.proven) && self.learned.echoes(lock.prompt.id)
        });
        let reads = text.as_ref().map_or(own, |text| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|word| matches!(word, "read" | "vared"))
        });
        self.front.wary = reads || self.front.wary && !own;
        // An Enter alone starts nothing, and what runs may go on.
        let asked = text.as_deref().is_none_or(trust::may_ask);
        self.front.asked = match &text {
            Some(text) if text.trim().is_empty() || !own => self.front.asked || asked,
            _ => asked,
        };
        self.front.open = match text.filter(|_| entered && shell && trusted) {
            Some(text) => self.front.open.then(&text),
            None => Open::default(),
        };
    }

    /// The line around the caret with all of its rows.
    fn read_again(&self, found: Found, caret: Caret) -> Found {
        let prompt = self
            .lock
            .as_ref()
            .filter(|_| self.front.editing())
            .map(|lock| {
                let line = &lock.base.line;
                let laid = lock.field.lay(line, self.grid.rows);
                let rows = laid.map_or(0, |laid| laid.end.1.saturating_sub(lock.field.top) + 1);
                (line.glyphs.get(..line.floor).unwrap_or_default(), rows)
            });
        find_line(&self.grid, caret, self.editor(), prompt).unwrap_or(found)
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
            let fish = editor == Editor::Fish;
            let fits = line
                .caret
                .checked_sub(typed.caret)
                .filter(|from| !alone || from + typed.glyphs.len() == line.glyphs.len())
                .filter(|&from| {
                    line.glyphs
                        .get(from..from + typed.glyphs.len())
                        .is_some_and(|shown| {
                            shown.iter().zip(&typed.glyphs).all(|(shown, typed)| {
                                shown.sym == typed.sym || fish && typed.alike(shown.sym.as_str())
                            })
                        })
                });
            if let Some(from) = fits.filter(|_| typed.glyphs.iter().any(|g| !g.sym.blank())) {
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
        let found = self.read_again(found, caret);
        let floor = self.same_line(&found).filter(|_| !turned);
        if let Some(at) = self.pending.iter().position(submits)
            && at < self.newest_contained(now)
            && self.taken(now, at, &found, floor)
        {
            if self.submitted() {
                self.credit(now, at + 1);
            }
            self.leave_line(at);
            self.left = false;
            self.new_line(now, found, caret, at + 1);
            return;
        }
        if turned && self.front.editing() {
            self.skip_submits(now);
        }
        match floor {
            Some(floor) => self.changed_line(now, found, caret, floor, fresh),
            None => self.other_line(now, found, caret, fresh, turned),
        }
    }

    /// The shell asks again: drops the submits that come first. Nothing was
    /// typed before them that could start a program, so it does not matter
    /// who read them.
    fn skip_submits(&mut self, now: Duration) {
        let read = self.pending.iter().take(self.newest_contained(now));
        let read = read.take_while(|pending| submits(pending)).count();
        self.pending.drain(..read);
    }

    /// The keys that may be on the screen and belong to this line.
    fn own_keys(&self, now: Duration) -> usize {
        let submit = self.pending.iter().position(submits);
        submit.unwrap_or(usize::MAX).min(self.newest_contained(now))
    }

    /// The first of the line's keys whose effect is not known.
    fn odd_key(&self, own: usize) -> Option<usize> {
        self.pending
            .iter()
            .take(own)
            .position(|pending| pending.state.is_none())
    }

    /// The caret stands on another line.
    fn other_line(&mut self, now: Duration, found: Found, caret: Caret, fresh: bool, turned: bool) {
        let own = self.own_keys(now);
        let answer = self.pending.iter().find(|pending| submits(pending));
        // The line was a command's, not one that was typed on.
        let command = self
            .lock
            .as_ref()
            .is_some_and(|lock| lock.prompt.trust == Some(Trust::Never));
        if !turned
            && !command
            && answer.is_some_and(|submit| submit.seen)
            && let Some(lock) = &mut self.lock
        {
            // Whatever moved the line, its submit is not known to be taken.
            lock.gone = true;
            return;
        }
        let asked = command && !turned && self.asks_again(&found);
        if asked {
            self.skip_submits(now);
        }
        let typed = self.typed_since(0, own, &found.line, true).is_some();
        // An editor may leave its line for a moment while it draws.
        let editor = |lock: &Lock| lock.prompt.trust > Some(Trust::Never);
        if turned
            || asked
            || self.pending.is_empty() && !self.lock.as_ref().is_some_and(editor)
            || self.lock.is_none()
            || typed && self.front.editing()
        {
            self.new_line(now, found, caret, 0);
        } else if !fresh {
            // The editor that still reads moved its line: it listed something,
            // or took several lines at once.
            let done = if self.front.editing() && self.lock.as_ref().is_some_and(editor) {
                self.odd_key(own).map_or(self.likely(own), |odd| odd + 1)
            } else {
                0
            };
            self.new_line(now, found, caret, done);
        }
    }

    /// The prompt is the same, and the text behind it is not as guessed.
    fn changed_line(
        &mut self,
        now: Duration,
        found: Found,
        caret: Caret,
        floor: usize,
        fresh: bool,
    ) {
        let Some(lock) = &self.lock else {
            return;
        };
        let was = &lock.base.line;
        let changed = was.caret != found.line.caret || !same_text(&was.glyphs, &found.line.glyphs);
        let untouched = was.glyphs.len() <= floor;
        let whole = untouched
            && (self.learned.echoes(lock.prompt.id) || lock.prompt.trust == Some(Trust::Known));
        let (own, newest) = (self.own_keys(now), self.newest_contained(now));
        let ahead = self.pending.front().is_some_and(|pending| !pending.seen);
        // The letters that must stand behind the prompt to tell that keys
        // before them are done with.
        let sure = if whole { 1 } else { 3 };
        if changed
            && let Some((count, from)) = self
                .behind_unread(own, &found.line)
                .filter(|_| ahead)
                .or_else(|| self.caught_up(newest, &found.line, sure))
                .or_else(|| Some((self.went_on(newest, &found.line)?, floor)))
            && from == floor
        {
            self.same_place(now, found, caret, floor, count);
            return;
        }
        if was.caret <= floor
            && changed
            && found.line.caret >= was.caret
            && self.pending.iter().all(|pending| !pending.seen)
        {
            // The prompt is still being drawn.
            self.new_line(now, found, caret, 0);
            return;
        }
        let Some(odd) = self.odd_key(own) else {
            if !fresh {
                let shown = if changed { self.likely(own) } else { 0 };
                self.same_place(now, found, caret, floor, shown);
            }
            return;
        };
        if !changed {
            return;
        }
        // A key that did nothing, and the letters after it.
        if let Some(count) = self.adds(odd + 1, own, &found.line, 1) {
            self.same_place(now, found, caret, floor, count);
            return;
        }
        match self.typed_since(odd + 1, own, &found.line, false) {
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
    pub(super) fn likely(&self, until: usize) -> usize {
        let trip = self.rtt.least() * 9 / 10;
        self.pending
            .iter()
            .take(until)
            .take_while(|pending| pending.at + trip <= self.heard)
            .count()
    }

    /// The caret stands on a line that was not there before, and the first
    /// `done` keys belong to what was before it.
    fn new_line(&mut self, now: Duration, mut found: Found, caret: Caret, done: usize) {
        let debts = self.moved_away(done);
        self.front.used |= done > 0 || debts.is_some();
        self.cook(done);
        self.pending.drain(..done.min(self.pending.len()));
        self.unsee();
        let until = self.own_keys(now);
        // A line editor has a prompt: what stands on its own is that.
        let typed = self.behind_unread(until, &found.line);
        let alone = self.front.editing() && typed.is_some_and(|(_, floor)| floor == 0);
        let typed = typed.filter(|_| !alone);
        let own = alone && (self.editor().is_none() || self.front.doubtful());
        let (count, floor) = typed.unwrap_or((0, found.line.caret));
        self.front.wary |= self.pending.iter().take(count).any(submits);
        self.cook(count);
        self.pending.drain(..count);
        found.line.floor = floor;
        self.lock_line(now, found, caret, false);
        if let (Some(lock), Some(debts)) = (&mut self.lock, debts) {
            (lock.strikes, lock.owes) = debts;
        }
        if let Some(lock) = self.lock.as_mut().filter(|_| own) {
            lock.own = true;
            lock.prompt.trust = Some(Trust::Never);
        }
    }

    /// Something else printed over a line that is still typed on, and may go
    /// on: what the line owes then.
    fn moved_away(&self, done: usize) -> Option<(u8, u8)> {
        let lock = self.lock.as_ref()?;
        let line = &lock.base.line;
        let on = lock.prompt.trust > Some(Trust::Never)
            && (line.glyphs.len() > line.floor || self.pending.iter().any(|key| key.drawn));
        let explained = done > 0
            || self
                .pending
                .iter()
                .any(|key| submits(key) || key.state.is_none());
        (on && !explained).then(|| {
            let strikes = lock.strikes;
            (strikes.saturating_add(1), 4 << strikes.min(3))
        })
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
            self.unsee();
        }
        let debts = self.debts(self.pending.iter().any(|pending| pending.drawn));
        if count > 0 {
            self.blame(count);
        }
        self.front.wary |= self.pending.iter().take(count).any(submits);
        self.cook(count);
        for pending in self.pending.drain(..count) {
            self.front.answer(pending.at);
            if pending.seen {
                self.rtt.sample(now.saturating_sub(pending.at));
            }
        }
        found.line.floor = floor;
        if let Some(lock) = &self.lock {
            restore_blanks(&lock.base.line, &mut found.line);
        }
        let proven = kept && self.lock.as_ref().is_some_and(|lock| lock.proven);
        let odd = self.lock.as_ref().is_some_and(|lock| lock.odd);
        let own = self.lock.as_ref().is_some_and(|lock| lock.own);
        let born = self.lock.as_ref().map_or(now, |lock| lock.born);
        self.lock_line(born, found, caret, proven);
        if let Some(lock) = &mut self.lock {
            lock.odd = odd;
            lock.own = own;
            (lock.strikes, lock.owes) = debts;
        }
        self.rejudge();
    }

    /// The strikes of the line, and what it owes, after another screen that
    /// was not foreseen. `wrong`: something was drawn over it.
    fn debts(&self, wrong: bool) -> (u8, u8) {
        let (strikes, owes) = self
            .lock
            .as_ref()
            .map_or((0, 0), |lock| (lock.strikes, lock.owes));
        if !wrong {
            return (strikes, owes);
        }
        (strikes.saturating_add(1), 1 << strikes.min(4))
    }

    /// `born`: since when the line is on the screen.
    pub(super) fn lock_line(
        &mut self,
        born: Duration,
        mut found: Found,
        caret: Caret,
        proven: bool,
    ) {
        if self.editor() == Some(Editor::Tty) && found.field.wrap == Wrap::Char {
            found.field.wrap = Wrap::Late;
        }
        let prompt = self.judge(caret, &found.line, born);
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
            waits: false,
            born,
            shown: false,
            was: None,
            gone: false,
            folds: self.editor() == Some(Editor::Fish),
            odd: false,
            strikes: 0,
            owes: 0,
            own: false,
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
                    .and_then(|caret| Some((find(&self.grid, caret)?, caret)));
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
            let unseen = matches!(front.key, Key::Text(_)) && front.seen && front.state.is_some();
            if let Some(lock) = self.lock.as_mut().filter(|lock| unseen && !lock.odd) {
                // Typing does not show here.
                lock.proven = false;
                self.learned.silent(lock.prompt.id);
            }
            self.blame(1);
            self.cook(1);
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
                    .is_some_and(|state| {
                        draw::fit(&self.grid, caret, lock, &[state], true).is_some()
                    })
        })
    }
}
