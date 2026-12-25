//! The engine's public face: pending keys, the lock on the input line, and
//! the guess drawn from them.

use crate::{
    Counters, Hint, Key, Overlay, Result, Screen, Style,
    apply::State,
    boxfind, draw,
    editor::Editor,
    field::{Field, Wrap, find},
    grid::{Caret, Grid},
    learn::{Edit, Learned, Prompt, leaves_line, prompt},
    line::Line,
    rtt::Rtt,
    trust::{Front, Trust},
};
use std::{collections::VecDeque, fmt, time::Duration};

#[path = "engine_box.rs"]
mod boxes;
pub(crate) use boxes::sent_copies;
#[path = "engine_editor.rs"]
mod editors;
#[path = "engine_line.rs"]
mod lines;
#[path = "engine_turns.rs"]
mod turns;

/// How long a screen that fits no guess may be a half-drawn one.
const HALF_DRAWN: Duration = Duration::from_millis(80);
/// How long a program that has a key may take to show it.
const REDRAW: Duration = Duration::from_millis(150);
/// Keys kept while the server is silent; more are sent but not guessed.
const MAX_PENDING: usize = 512;

#[derive(Clone, Debug)]
pub(crate) struct Pending {
    pub(crate) key: Key,
    pub(crate) at: Duration,
    /// This key's number since the engine was made, from 1.
    number: u64,
    /// The line after this key; `None` from the first unknowable key on.
    pub(crate) state: Option<State>,
    pub(crate) edit: Option<Edit>,
    /// The caret on the confirmed screen when the key was sent.
    caret: Option<Caret>,
    /// For a submit: how often the submitted line already stood above the
    /// caret when it was sent.
    copies: usize,
    /// The last piece of its key: a text of several characters is kept as
    /// one piece each, because Codex shows a commit one by one.
    whole: bool,
    /// The box that was on the user's screen when the key was sent.
    home: Option<u64>,
    drawn: bool,
    /// The line it goes to was on the screen when it was pressed.
    seen: bool,
    /// A submit that nothing showed to be taken: it does not expire.
    kept: bool,
}

/// The input line the guesses are made on.
#[derive(Clone, Debug)]
pub(crate) struct Lock {
    pub(crate) field: Field,
    pub(crate) base: State,
    pub(crate) caret: Caret,
    prompt: Prompt,
    /// Typing was seen to show on this very line.
    proven: bool,
    /// Since when the screen fits none of the guesses.
    missed: Option<Duration>,
    /// When this line was first on the screen.
    born: Duration,
    /// It was trusted when another program began to read.
    shown: bool,
    /// What its prompt allowed then.
    was: Option<Trust>,
    /// The line is no longer on the screen; it is kept to tell when its
    /// submit was taken.
    gone: bool,
    /// The editor may show a letter in its suggestion's case.
    pub(crate) folds: bool,
    /// A key may have changed what letters do (a search, a command mode).
    odd: bool,
    /// How often the screen contradicted what was drawn on this line, and how
    /// many letters have to show as computed before the next one is drawn.
    strikes: u8,
    owes: u8,
    /// What stands where a prompt would is what the user typed.
    own: bool,
    /// Such a screen still shows this box, with a text that cannot be
    /// explained yet: the next screen or an overdue key decides.
    waits: bool,
}

/// Predicted echo for one terminal of one connection. Make a new one (or
/// `reset`) when the destination, boot or size changes: a guess never
/// outlives the screen it was made for.
#[derive(Default)]
pub struct Engine {
    /// The hint told of another program, and its screen has not come yet.
    aside: bool,
    counters: Counters,
    /// Takes over while a full-screen editor is on the screen.
    editor: Editor,
    front: Front,
    grid: Grid,
    learned: Learned,
    /// The line editor stopped reading since the line was locked.
    left: bool,
    lock: Option<Lock>,
    overlay: Option<Overlay>,
    pending: VecDeque<Pending>,
    program: Option<String>,
    /// Keys that the kernel showed while no editor read: the program had them,
    /// or the next prompt reads them and shows them again.
    cooked: VecDeque<Pending>,
    /// Bracketed paste and alternate screen, as the hint told them.
    modes: (Option<bool>, Option<bool>),
    /// Keys the server is known to have had, and since when.
    received: (u64, Duration),
    rtt: Rtt,
    /// The last time any screen arrived.
    heard: Duration,
    numbered: u64,
}

/// Never prints a character: only what is known about the line and the keys.
impl fmt::Debug for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Engine({})", self.trace())
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// `key` was sent to the program at `now`.
    pub fn key(&mut self, now: Duration, key: &Key) {
        self.numbered += 1;
        self.counters.keys = self.counters.keys.saturating_add(1);
        if self.editor_key(now, key) {
            return;
        }
        let pieces = self.meant(key).map_or_else(|| pieces(key), |key| vec![key]);
        if self.pending.len() + pieces.len() > MAX_PENDING {
            // Some of them may still be read, by a prompt that shows them.
            self.unlock();
            self.pending.clear();
            self.learned = Learned::default();
        }
        let first = self.pending.len();
        let last = pieces.len().saturating_sub(1);
        for (index, piece) in pieces.into_iter().enumerate() {
            self.push(now, piece, index == last);
        }
        self.draw();
        let sent = || self.pending.iter().skip(first);
        let count = if first < self.pending.len() && sent().all(|pending| pending.drawn) {
            &mut self.counters.drawn
        } else if sent().all(|pending| pending.state.is_some()) {
            &mut self.counters.withheld
        } else {
            &mut self.counters.silent
        };
        *count = count.saturating_add(1);
    }

    fn push(&mut self, now: Duration, key: Key, whole: bool) {
        let (edit, state) = self.after(now, self.pending.len(), &key);
        let copies = if leaves_line(&key) {
            self.copies(self.pending.len())
        } else {
            0
        };
        let seen = self.sees_line();
        if matches!(key, Key::Named(crate::Named::Enter, _)) {
            self.front.submitted.get_or_insert(now);
        }
        self.escaped(&key);
        self.pending.push_back(Pending {
            key,
            at: now,
            number: self.numbered,
            state,
            edit,
            caret: self.grid.caret,
            copies,
            whole,
            home: self.box_in_sight(),
            drawn: false,
            seen,
            kept: false,
        });
    }

    /// The server had received the first `keys` keys (as `Counters::keys`
    /// counts them) by `now`, whether or not the screen shows them. Optional:
    /// it lets the engine tell a slow network from a key that was ignored.
    pub fn received(&mut self, now: Duration, keys: u64) {
        self.editor.received(now, keys);
        if keys > self.received.0 {
            self.received = (keys, now);
            let known = self.pending.iter().take_while(|p| p.number <= keys);
            if let Some(pending) = known.last() {
                self.front.answer(pending.at);
                if pending.number == keys {
                    self.rtt.sample(now.saturating_sub(pending.at));
                }
            }
        }
    }

    /// The server's screen as of `now`. Withdraws or confirms guesses.
    pub fn frame(&mut self, now: Duration, screen: &dyn Screen, hint: Hint<'_>) -> Result<()> {
        let (cols, rows) = screen.size();
        if cols == 0 || rows == 0 {
            return Err(crate::Error::EmptyScreen { cols, rows });
        }
        let resized = (cols, rows) != (self.grid.cols, self.grid.rows);
        if resized {
            self.unlock();
        }
        self.heard = now;
        self.grid.read(screen);
        let turned = self.hear(now, hint, resized);
        boxfind::notice(&mut self.grid);
        if self.edits(now, hint, turned) {
            return Ok(());
        }
        if turned && self.on_line() {
            self.withdraw();
            self.miss(now, true);
            self.draw();
            return Ok(());
        }
        if turned {
            self.drop_field();
        }
        self.rejudge();
        match self.fit() {
            Some(count) if !self.submitted() && self.in_time(now, count) => {
                self.confirm(now, count, true);
            }
            early => {
                let last = early.and_then(|count| self.pending.get(count.checked_sub(1)?));
                if let Some(last) = last.filter(|_| self.received.0 == 0) {
                    // Nothing else would tell that the network got faster.
                    self.rtt.sample(now.saturating_sub(last.at));
                }
                self.miss(now, false);
            }
        }
        self.draw();
        Ok(())
    }

    /// The hint changed without a new screen: the server reports a program's
    /// name later than what the program draws.
    pub fn hint(&mut self, now: Duration, hint: Hint<'_>) {
        let turned = self.hear(now, hint, false);
        if self.editor.is_on() {
            self.aside |= turned;
            self.follow_editor();
            return;
        }
        if turned && self.on_line() {
            // The screen that shows why is on its way.
            self.withdraw();
        } else if turned {
            self.drop_field();
        } else {
            self.rejudge();
        }
        self.draw();
    }

    /// Takes the hint in; true when another program reads now.
    fn hear(&mut self, now: Duration, hint: Hint<'_>, resized: bool) -> bool {
        let renamed = self.program.as_deref() != hint.program;
        if renamed {
            self.program = hint.program.map(str::to_owned);
        }
        let modes = (hint.bracketed_paste, hint.alternate_screen);
        let turned = modes != self.modes;
        self.left |= self.modes.0 == Some(true) && modes.0 == Some(false);
        if modes.0 != self.modes.0 {
            self.cooked_come_back(modes.0 == Some(true));
        }
        self.modes = modes;
        let ruled = self.front.governs();
        self.front.hear(
            now,
            hint.program,
            hint.bracketed_paste,
            hint.alternate_screen,
        );
        self.grid.outside.hear(&hint, resized);
        if self.editor.is_on() {
            // It has no line of its own.
        } else if ruled != self.front.governs() {
            // What was found by other rules is found again.
            self.unlock();
            self.relock_on(now, false, true);
        } else if renamed && self.on_line() {
            // The same keys do something else there.
            self.replay();
        }
        turned
    }

    /// Time passed without a key or a frame. Returns true when the overlay
    /// changed. Afterwards `deadline` is later than `now`, or none.
    pub fn tick(&mut self, now: Duration) -> bool {
        if self.deadline().is_none_or(|deadline| now < deadline) {
            return false;
        }
        if self.editor.is_on() {
            return self.editor_tick(now);
        }
        let before = self.overlay.clone();
        if self.expired(now) {
            self.swallowed(now);
        }
        if self.missed_since().is_some_and(|since| since <= now) {
            self.relock(now, false);
            if self.missed_since().is_some_and(|since| since <= now) {
                if self.box_in_sight().is_some()
                    && let Some(lock) = &mut self.lock
                {
                    lock.waits = true;
                } else {
                    // No line was found on this screen: wait for another one.
                    self.lose();
                }
            }
        }
        self.draw();
        before != self.overlay
    }

    /// When a screen that fits no guess stops counting as half drawn.
    fn missed_since(&self) -> Option<Duration> {
        self.lock
            .as_ref()
            .filter(|lock| !lock.gone && !lock.waits)
            .and_then(|lock| lock.missed)
            .map(|since| since + HALF_DRAWN)
    }

    /// When `tick` next has something to do, if it does.
    pub fn deadline(&self) -> Option<Duration> {
        if self.editor.is_on() {
            return self.editor.deadline();
        }
        [self.missed_since(), self.expiry()]
            .into_iter()
            .flatten()
            .min()
    }

    /// What to draw over the confirmed screen; `None` draws it as it is.
    pub fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }

    /// Whether an answer to `pending` is still to come. What is typed where
    /// nothing shows gets none beyond the server's receipt.
    fn waits(&self, pending: &Pending) -> bool {
        if !self.may_be_read_later(pending) {
            return true;
        }
        match self.received {
            (0, _) => self.heard <= pending.at + self.rtt.overdue(),
            (keys, _) => pending.number > keys,
        }
    }

    /// Keys sent whose result no screen has shown yet.
    pub fn waiting(&self) -> usize {
        if self.editor.is_on() {
            return self.editor.waiting();
        }
        let waits = |pending: &&Pending| pending.whole && self.waits(pending);
        self.pending.iter().filter(waits).count()
    }

    /// Since when the oldest key that is still unanswered waits.
    pub fn waiting_since(&self) -> Option<Duration> {
        if self.editor.is_on() {
            return self.editor.waiting_since();
        }
        let oldest = self.pending.iter().find(|pending| self.waits(pending));
        oldest.map(|pending| pending.at)
    }

    /// Whether the terminal's own cursor, hidden or not, stands on the caret
    /// of the last screen. A program may draw its caret and park the cursor
    /// elsewhere.
    pub fn cursor_on_caret(&self) -> bool {
        self.grid.parked
    }

    /// Forgets every pending key and guess, keeping what was learned about
    /// prompts only when `same_program`.
    pub fn reset(&mut self, same_program: bool) {
        self.editor.reset(same_program);
        self.pending.clear();
        self.cooked.clear();
        self.overlay = None;
        if same_program && self.on_line() && self.front.editing() {
            // The next screen tells whether the line is still there; nothing
            // is drawn on it before.
            self.withdraw();
        } else {
            self.unlock();
        }
        if !same_program {
            self.learned = Learned::default();
            self.rtt = Rtt::default();
        }
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// The line went from the screen while a submit is on its way.
    fn lose(&mut self) {
        match &mut self.lock {
            Some(lock) if lock.prompt.trust.is_some() => lock.gone = true,
            _ => self.unlock(),
        }
    }

    fn unlock(&mut self) {
        self.lock = None;
        for pending in &mut self.pending {
            pending.state = None;
        }
    }

    /// The line after `key` typed behind the first `count` pending keys.
    fn after(&self, now: Duration, count: usize, key: &Key) -> (Option<Edit>, Option<State>) {
        let Some(lock) = &self.lock else {
            return (None, None);
        };
        let state = match count.checked_sub(1) {
            None => Some(&lock.base),
            Some(last) => self.pending.get(last).and_then(|p| p.state.as_ref()),
        };
        let Some(state) = state else {
            return (None, None);
        };
        let (edit, next) = self.pressed((now, count), &lock.field, state, key);
        // A line that leaves its known rows cannot be placed.
        match next {
            Some(next) if lock.field.lay(&next.line, self.grid.rows).is_none() => {
                (Some(Edit::Wrap), None)
            }
            next => (edit, next),
        }
    }

    /// Recomputes every pending key's result from the locked line.
    fn replay(&mut self) {
        for index in 0..self.pending.len() {
            let Some((at, key)) = self.pending.get(index).map(|p| (p.at, p.key.clone())) else {
                return;
            };
            let (edit, state) = self.after(at, index, &key);
            if let Some(pending) = self.pending.get_mut(index) {
                let known = pending.state.is_some();
                pending.edit = edit;
                pending.state = state;
                if !known && leaves_line(&key) {
                    // Its line stood there before, from another time.
                    let copies = self.copies(index);
                    if let Some(pending) = self.pending.get_mut(index) {
                        pending.copies = copies;
                    }
                }
            }
        }
    }

    /// How often the line behind the first `count` pending keys stands above
    /// the caret, as shells leave a submitted line.
    fn copies(&self, count: usize) -> usize {
        let (Some(lock), Some(caret)) = (&self.lock, self.grid.caret) else {
            return 0;
        };
        let state = match count.checked_sub(1) {
            None => Some(&lock.base),
            Some(last) => self.pending.get(last).and_then(|p| p.state.as_ref()),
        };
        state.map_or(0, |state| {
            draw::copies(&self.grid, caret, lock.field, &state.line)
        })
    }

    /// The oldest submit was taken: its line stands above the caret now.
    fn submitted(&self) -> bool {
        self.pending
            .iter()
            .enumerate()
            .find(|(_, pending)| leaves_line(&pending.key))
            .is_some_and(|(at, submit)| self.copies(at) > submit.copies)
    }

    /// How many pending keys the screen contains, if it fits a guess. Of
    /// several that fit, the fewest: the keys after it are drawn anyway.
    fn fit(&self) -> Option<usize> {
        let lock = self.lock.as_ref()?;
        let caret = self.grid.caret?;
        let states = std::iter::once(Some(&lock.base))
            .chain(self.pending.iter().map(|pending| pending.state.as_ref()))
            .map_while(|state| state);
        let states: Vec<&State> = states.collect();
        // A line editor's prompt on another row, with a submit on its way, is
        // the next prompt rather than this line moved.
        let fixed = lock.field.wrap == Wrap::Char
            && self.pending.iter().any(|pending| leaves_line(&pending.key));
        draw::fit(&self.grid, caret, lock, &states, fixed)
    }

    /// The screen shows the first `count` pending keys. `timely`: this very
    /// screen brought them.
    fn confirm(&mut self, now: Duration, count: usize, timely: bool) {
        let Some(caret) = self.grid.caret else {
            return;
        };
        let state = match count.checked_sub(1) {
            None => self.lock.as_ref().map(|lock| lock.base.clone()),
            Some(last) => self.pending.get(last).and_then(|p| p.state.clone()),
        };
        let settled = state.as_ref().and_then(|state| self.settle(caret, state));
        let before = self.lock.as_ref().map(|lock| lock.field);
        let (Some(state), Some(lock)) = (state, self.lock.as_mut()) else {
            return;
        };
        if let Some(field) = settled {
            lock.field = field;
        } else {
            let rows = caret.y;
            let Some(laid) = lock.field.lay(&state.line, self.grid.rows) else {
                return;
            };
            let top = (u32::from(lock.field.top) + u32::from(rows))
                .saturating_sub(u32::from(laid.caret.1));
            lock.field.top = u16::try_from(top).unwrap_or(lock.field.top);
        }
        lock.caret = caret;
        lock.missed = None;
        lock.gone = false;
        lock.waits = false;
        lock.base = draw::confirmed(&self.grid, lock.field, state);
        let id = lock.prompt.id;
        // A letter that was erased again, or a screen that never changed,
        // shows nothing.
        let letters = self.pending.iter().take(count).rev();
        let proof = (timely || self.in_box())
            && letters
                .take_while(|pending| matches!(pending.key, Key::Text(_)))
                .any(|pending| pending.edit.is_some() && self.proves(now, pending));
        if let Some(lock) = self.lock.as_mut().filter(|_| proof) {
            lock.proven = true;
            if lock.prompt.trust != Some(Trust::Never) {
                self.learned.echoed(id);
            }
        }
        if let Some(lock) = self.lock.as_mut().filter(|_| timely && count > 0) {
            lock.owes = lock.owes.saturating_sub(1);
        }
        self.cook(count);
        for pending in self.pending.drain(..count) {
            let took = now.saturating_sub(pending.at);
            if let Some(edit) = pending.edit {
                self.learned.right(id, edit);
            }
            self.front.answer(pending.at);
            if !timely {
                continue;
            }
            if pending.drawn && pending.whole {
                self.counters.confirm(took);
            }
            self.rtt.sample(took);
        }
        self.remember_box(before);
        self.replay();
    }

    /// The screen fits no guess: half drawn, or guessed wrong, or changed by
    /// something else than the keys.
    fn miss(&mut self, now: Duration, turned: bool) {
        if let Some(lock) = &mut self.lock {
            lock.missed.get_or_insert(now);
        }
        self.relock_on(now, true, turned);
    }

    fn relock(&mut self, now: Duration, strict: bool) {
        self.relock_on(now, strict, false);
    }

    /// Finds the input line again on the current screen, and how many of the
    /// pending keys it already contains. `strict` accepts only an echo.
    fn relock_on(&mut self, now: Duration, strict: bool, turned: bool) {
        let Some(caret) = self.grid.caret else {
            return;
        };
        let Some(mut found) = find(&self.grid, caret) else {
            return;
        };
        if self.governs(found.field.wrap) {
            if self.leave_field(strict && !turned) {
                self.relock_line(now, found, caret, strict, turned);
            }
            return;
        }
        if self.on_line() {
            self.hand_over();
        }
        let newest = self.newest_contained(now);
        let oldest = self.surely_contained(now);
        let from = self.lock.as_ref().map(|lock| lock.caret);
        let echo = draw::echoed(
            &self.pending_keys(),
            from,
            caret,
            &found.line,
            oldest..=newest,
            matches!(found.field.wrap, Wrap::Box(_)),
        );
        let telling = echo.as_ref().is_some_and(|echo| echo.telling);
        let (count, echoed) = match echo {
            _ if let Some(count) = self.emptied(&found, newest) => (count, 0),
            Some(echo) => (echo.count, echo.glyphs),
            None if let Some(count) = self.answered(caret, &found.line, newest) => (count, 0),
            None if self.recalled(&found, now) => (1, 0),
            None if oldest == self.pending.len() && (!strict || self.pending.is_empty()) => {
                (oldest, 0)
            }
            None => return,
        };
        let fresh = self
            .pending
            .iter()
            .take(count)
            .any(|pending| leaves_line(&pending.key));
        // The same prompt as before: what was editable still is.
        let known = self.lock.as_ref().and_then(|lock| {
            let floor = lock.base.line.floor;
            let same = !fresh
                && boxes::prompt(&lock.field) == boxes::prompt(&found.field)
                && floor <= found.line.caret
                && lock.base.line.glyphs.get(..floor).map(texts)
                    == found.line.glyphs.get(..floor).map(texts);
            same.then_some((floor, lock.proven))
        });
        found.line.floor = known.map_or(found.line.caret - echoed.min(found.line.caret), |k| k.0);
        let by_nature = self.shows(&found.field);
        let prompt = match boxes::prompt(&found.field) {
            Some(prompt) => {
                self.recognise(caret, &mut found);
                found.line.floor = 0;
                prompt
            }
            None => self.prompt(caret, &found.line),
        };
        if self.submitted() {
            self.credit(now, count);
        } else if !fresh {
            self.blame(count);
        }
        let boxed = matches!(found.field.wrap, Wrap::Box(_));
        let here = boxed || self.pressed_here() >= count;
        self.pending.drain(..count);
        if known.is_none() {
            self.unsee();
        }
        let telling = telling && echoed > 0 && here;
        let proven = telling || by_nature || known.is_some_and(|known| known.1);
        if telling {
            self.learned.echoed(prompt.id);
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
            born: now,
            shown: false,
            was: None,
            gone: false,
            folds: false,
            odd: false,
            strikes: 0,
            owes: 0,
            own: false,
            waits: false,
        });
        self.remember_box(None);
        self.replay();
    }

    fn prompt(&self, caret: Caret, line: &Line) -> Prompt {
        prompt(&self.grid, line, self.modes, caret.shape)
    }

    /// The one submit that is waiting has brought a prompt known to echo:
    /// the keys up to it, or `None`. With a second submit on its way the
    /// prompt could answer the first, and what follows could be a secret.
    fn answered(&self, caret: Caret, line: &Line, newest: usize) -> Option<usize> {
        let mut submits = self
            .pending
            .iter()
            .enumerate()
            .filter(|(_, pending)| leaves_line(&pending.key));
        let (at, submit) = submits.next()?;
        if submits.next().is_some() || at >= newest {
            return None;
        }
        let elsewhere = self.submitted() || submit.caret.is_some_and(|sent| sent.y != caret.y);
        let prompt = self.prompt(caret, line);
        (elsewhere && prompt.trusted && self.learned.echoes(prompt.id)).then_some(at + 1)
    }

    fn pending_keys(&self) -> Vec<(&Key, Option<Caret>)> {
        self.pending
            .iter()
            .map(|pending| (&pending.key, pending.caret))
            .collect()
    }

    /// The submitted line stands on the screen as it was guessed.
    fn credit(&mut self, now: Duration, count: usize) {
        let Some(id) = self.lock.as_ref().map(|lock| lock.prompt.id) else {
            return;
        };
        for pending in self.pending.iter().take(count) {
            if let (Some(edit), true) = (pending.edit, pending.state.is_some()) {
                self.learned.right(id, edit);
            }
            if pending.drawn && pending.whole {
                self.counters.confirm(now.saturating_sub(pending.at));
            }
        }
    }

    /// Counts a drawn guess that did not come true, once per withdrawal.
    fn blame(&mut self, count: usize) {
        let Some(lock) = &self.lock else {
            return;
        };
        let ruled = lock.prompt.trust.is_some();
        if let Some(pending) = self.pending.front()
            && count > 0
            && pending.state.is_some()
        {
            // Output of another program spoils any line: that says nothing
            // about plain typing.
            if let Some(edit) = pending.edit.filter(|edit| !ruled || edit.needs_proof()) {
                self.learned.wrong(lock.prompt.id, edit);
            }
            if pending.drawn {
                self.counters.repaired = self.counters.repaired.saturating_add(1);
            }
        }
    }

    /// Keys sent early enough that the screen may show them.
    fn newest_contained(&self, now: Duration) -> usize {
        let trip = self.rtt.least() * 3 / 4;
        self.pending
            .iter()
            .take_while(|pending| pending.at + trip <= now)
            .count()
    }

    /// Whether an answer to the first `count` keys can be here. On a line the
    /// result of an unknown key may look like that of a later one.
    fn in_time(&self, now: Duration, count: usize) -> bool {
        let trip = self.rtt.quickest() * 9 / 10;
        let last = count.checked_sub(1).and_then(|last| self.pending.get(last));
        !self.on_line() || last.is_none_or(|last| last.at + trip <= now)
    }

    /// Keys whose effect must be on the screen by now, if they have one.
    fn surely_contained(&self, now: Duration) -> usize {
        self.pending
            .iter()
            .take_while(|pending| self.settled(pending).is_some_and(|at| at <= now))
            .count()
    }

    /// When `pending` can no longer be on its way.
    fn settled(&self, pending: &Pending) -> Option<Duration> {
        let (keys, at) = self.received;
        if pending.kept || self.may_be_read_later(pending) {
            return None;
        }
        if pending.number <= keys {
            return Some(at + self.redraw(pending));
        }
        // Where receipts come, a key without one is still on its way.
        if keys > 0 {
            return None;
        }
        // Without a receipt, only a server that was heard since can have
        // ignored the key; otherwise the network is slow.
        (self.heard > pending.at + self.rtt.least()).then(|| pending.at + self.rtt.overdue())
    }

    fn expiry(&self) -> Option<Duration> {
        self.settled(self.pending.front()?)
    }

    fn expired(&self, now: Duration) -> bool {
        self.expiry().is_some_and(|at| at <= now)
    }

    /// The oldest key was received and changed nothing.
    fn swallowed(&mut self, now: Duration) {
        if self.on_line() {
            self.swallowed_line(now);
            return;
        }
        if let Some(shown) = self.shown_already(self.surely_contained(now)) {
            self.confirm(now, shown, false);
        }
        let count = self.surely_contained(now);
        if count == 0 {
            return;
        }
        if let Some(lock) = &mut self.lock
            && self
                .pending
                .front()
                .is_some_and(|pending| boxes::typed(&lock.field, pending))
        {
            // Typing does not show here (a password, a command mode).
            lock.proven = false;
            self.learned.silent(lock.prompt.id);
        }
        if count == self.pending.len() {
            self.relock(now, false);
            if self.pending.len() < count {
                return;
            }
        }
        self.blame(count);
        self.pending.drain(..count);
        self.relock(now, true);
        if self.lock.is_some() {
            self.replay();
        }
    }

    /// Rebuilds the overlay from the last guess that may be shown.
    fn draw(&mut self) {
        self.overlay = None;
        if self.hushed() {
            self.pending.iter_mut().for_each(|key| key.drawn = false);
            return;
        }
        for pending in &mut self.pending {
            pending.drawn &= pending.state.is_some();
        }
        let Some(lock) = &self.lock else {
            return;
        };
        let hidden = lock.missed.is_some() || !self.trusted(lock);
        let ruled = lock.prompt.trust.is_some();
        let drawable = if ruled {
            self.drawable(!hidden)
        } else if self.in_box() {
            self.pending.len()
        } else {
            self.pressed_here()
        };
        for pending in self.pending.iter_mut().skip(drawable) {
            pending.drawn = false;
        }
        if hidden {
            return;
        }
        let known: Vec<bool> = self
            .pending
            .iter()
            .map(|pending| self.knows(&pending.key))
            .collect();
        let id = lock.prompt.id;
        let boxed = matches!(lock.field.wrap, Wrap::Box(_));
        let learned = &self.learned;
        // A commit of several characters shows as a whole or not at all: a
        // program may move all of it to the next row.
        let mut keys = 0;
        let typed = self.pending.iter().zip(known).take(drawable);
        for (index, (pending, known)) in typed.enumerate() {
            let (Some(_), Some(edit)) = (&pending.state, pending.edit) else {
                break;
            };
            // A box shows what is typed into it: what was typed before it
            // came up may have been meant for something that does not.
            let meant = !boxed || pending.home == Some(id);
            if !meant || !learned.reliable(id, edit, boxed, known) {
                break;
            }
            if pending.whole {
                keys = index + 1;
            }
        }
        for pending in self.pending.iter_mut().take(keys) {
            pending.drawn = true;
        }
        let shown = keys
            .checked_sub(1)
            .and_then(|last| self.pending.get(last)?.state.as_ref());
        if let Some(state) = shown {
            self.overlay = draw::overlay(&self.grid, lock, state);
        }
    }
}

/// A key as the pieces a program may show it in.
fn pieces(key: &Key) -> Vec<Key> {
    let one = |c: char| Key::Text(c.to_string());
    match key {
        Key::Text(text) if text.chars().nth(1).is_some() => text.chars().map(one).collect(),
        _ => vec![key.clone()],
    }
}

fn texts(glyphs: &[crate::line::Glyph]) -> Vec<&str> {
    glyphs.iter().map(|glyph| glyph.sym.as_str()).collect()
}

/// The look a typed character gets: that of the text it continues.
fn typed_style(state: &State) -> Style {
    let line = &state.line;
    line.caret
        .checked_sub(1)
        .filter(|&at| at >= line.floor)
        .and_then(|at| line.glyphs.get(at))
        .map_or_else(Style::default, |glyph| Style {
            // A paste stands in reverse video until the next key.
            modifier: glyph.style.modifier & !Style::REVERSED,
            ..glyph.style
        })
}

#[cfg(test)]
#[path = "fuzz_tests.rs"]
mod fuzz_tests;
#[cfg(test)]
#[path = "line_tests.rs"]
mod line_tests;
#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "fuzz/world.rs"]
mod world;
