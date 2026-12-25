//! Predicted echo in one terminal view: what the user typed is drawn over
//! the confirmed frame until the server's own frame shows it.
//!
//! `yebisu_predict::Engine` makes the guesses. This module binds one engine
//! to the exact `Destination` of the frame the view draws, and gives it only
//! the keys sent there and only that terminal's cells. `terminal.live` is
//! never written: `drawn` patches a copy of the confirmed frame, which the
//! painter and every IME coordinate read (docs/predicted-echo.md). Selection,
//! links, find, history and the observation record read the confirmed frame.
//!
//! Nothing here is logged or stored, and a key is never sent again.
mod compose;
mod latency;
mod report;
mod screen;
mod typing;

pub(crate) use typing::Typing;

use crate::{
    live::Live,
    terminal::InputTarget,
    terminal_input::Destination,
    terminal_painter::{Highlight, Tint},
};
use compose::{Composed, Guess};
use report::Tally;
use screen::{Reader, Region};
use sheprd_client::protocol::{ClientPaneInputEvent, PaneSurfaceFrame};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_predict::{Engine, Hint, Key};

/// How long the oldest guess waits before the unconfirmed characters are
/// drawn apart. A fast network confirms sooner and shows no mark at all.
const MARK_AFTER: Duration = Duration::from_millis(80);
/// How long the oldest key waits before the status bar says so.
const STALE_AFTER: Duration = Duration::from_millis(1500);
/// A longer paste is never guessed, so its text is not copied to the engine.
const MAX_PASTE_BYTES: usize = 1024;
/// Sent keys whose input command the server has not reported yet.
const MAX_COMMANDS: usize = 1024;

/// The engine's key for an input event, read before the event is sent.
/// `None` types nothing: a key release.
pub(crate) fn key(event: &ClientPaneInputEvent) -> Option<Key> {
    match event {
        // The program decides what a mouse report does to its screen.
        ClientPaneInputEvent::Mouse { .. } => Some(Key::Other),
        ClientPaneInputEvent::Paste(text) if text.len() > MAX_PASTE_BYTES => Some(Key::Other),
        event => yebisu_predict::herdr::key(event),
    }
}

/// What the connection knows about the program beside its screen, and how
/// many input commands of this connection the server has had. The one place
/// that reads them from `Live`. Herdr 2's belong to the focused pane, which
/// is the target, and to the very frame (`live::TypingHint`).
fn hint<'a>(live: &'a Live, target: &InputTarget, herdr1: bool) -> (Hint<'a>, Option<u64>) {
    let InputTarget::Pane(id) = target else {
        return (Hint::default(), None);
    };
    if !herdr1 {
        let typing = &live.typing;
        let hint = Hint {
            program: typing.program.as_deref(),
            bracketed_paste: typing.bracketed_paste,
            alternate_screen: typing.alternate_screen,
        };
        // Zero until the first receipt, and for good without any.
        return (hint, (live.received > 0).then_some(live.received));
    }
    let pane = live
        .surface
        .as_ref()
        .and_then(|surface| surface.panes.iter().find(|pane| pane.pane_id == *id));
    let program = live
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.agents.iter().find(|agent| agent.pane_id == *id))
        .and_then(|agent| agent.agent.as_deref());
    let hint = Hint {
        program,
        bracketed_paste: None,
        alternate_screen: pane.map(|pane| pane.alternate_screen_active),
    };
    (hint, None)
}

/// The terminal the engine reads and the keys must go to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bound {
    destination: Destination,
    region: Region,
}

impl Bound {
    /// The input target of the drawn frame, unless that frame shows its
    /// scrollback: the input line is then not where the cells are.
    fn of(live: &Live, generation: u64) -> Option<Self> {
        let destination = crate::terminal_input::destination(live, generation)?;
        let region = Region::of(live.surface.as_ref()?, &destination.target)?;
        Some(Self {
            destination,
            region,
        })
    }
}

/// The same terminal of the same server run over the same connection. The
/// epoch may differ: a gap in the frames advances it.
fn same_place(a: &Destination, b: &Destination) -> bool {
    a.generation == b.generation && a.boot == b.boot && a.target == b.target
}

/// A key the server has not answered yet, in the engine's own order.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    at: Duration,
    /// A keystroke of the user, not a barrier for input sent another way.
    typed: bool,
}

/// An owned copy of a hint, to notice that it changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Told {
    program: Option<String>,
    bracketed_paste: Option<bool>,
    alternate_screen: Option<bool>,
}

impl Told {
    fn of(hint: Hint<'_>) -> Self {
        Self {
            program: hint.program.map(str::to_owned),
            bracketed_paste: hint.bracketed_paste,
            alternate_screen: hint.alternate_screen,
        }
    }
}

/// How long typing has waited for the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unconfirmed {
    /// Keystrokes without an answer; `None` while none of them is drawn, so
    /// that a hidden input's length is not told either.
    pub(crate) keys: Option<usize>,
    pub(crate) waited: Duration,
}

/// One terminal view's guesses.
#[derive(Default)]
pub(crate) struct Predictor {
    engine: Engine,
    /// The engine's time counts from the first use.
    origin: Option<Instant>,
    bound: Option<Bound>,
    /// The last destination bound, which the engine's knowledge belongs to.
    place: Option<Destination>,
    /// The newest confirmed frame of the view and when it was first seen.
    read: Option<(Arc<PaneSurfaceFrame>, Duration)>,
    /// The engine has had `read`.
    fed: bool,
    /// What the engine was last told beside the frame.
    told: Told,
    /// The last key that left for a terminal the engine did not follow then.
    unseen: Option<(Destination, Duration)>,
    waiting: VecDeque<Waiting>,
    /// Input commands of a connection generation, and which of them carried
    /// which of the engine's keys.
    commands: (u64, u64),
    numbers: VecDeque<(u64, u64)>,
    /// The connection reports how many input commands the server has had.
    receipts: bool,
    /// `TerminalInput::retirement_revision` when last bound: a detach ends
    /// every guess even if the destination comes back equal.
    retirement: u64,
    composed: Option<Composed>,
    /// Barriers given to the engine as keys, and keys it was not given.
    barriers: u64,
    unfollowed: u64,
    reported: Tally,
}

impl Predictor {
    fn at(&mut self, now: Instant) -> Duration {
        now.saturating_duration_since(*self.origin.get_or_insert(now))
    }

    /// Follows the frame the view draws: binds or drops the engine, gives it
    /// a frame it has not had, and lets time pass. Returns whether what is
    /// drawn over the frame may have changed.
    pub(crate) fn sync(
        &mut self,
        live: &Live,
        generation: u64,
        retirement: u64,
        herdr1: bool,
        blocked: bool,
        now: Instant,
    ) -> bool {
        let now = self.at(now);
        let mut changed = false;
        match &live.surface {
            Some(surface) => {
                if !self.shows(surface) {
                    self.read = Some((surface.clone(), now));
                    self.fed = false;
                }
            }
            None => self.read = None,
        }
        let next = if blocked {
            None
        } else {
            Bound::of(live, generation)
        };
        if retirement != self.retirement || next != self.bound {
            self.retirement = retirement;
            changed |= self.release();
            if let Some(next) = next {
                self.bind(next);
            }
        }
        changed |= self.feed(live, herdr1) || self.tell(live, herdr1, now);
        // Most receipts come without a frame, and for a key that is not
        // echoed no frame follows.
        if let Some(bound) = &self.bound
            && let (_, Some(commands)) = hint(live, &bound.destination.target, herdr1)
        {
            self.receipt(commands, now);
        }
        if self.engine.deadline().is_some_and(|due| due <= now) && self.engine.tick(now) {
            self.stale();
            changed = true;
        }
        self.settle();
        changed
    }

    fn shows(&self, surface: &Arc<PaneSurfaceFrame>) -> bool {
        self.read
            .as_ref()
            .is_some_and(|(read, _)| Arc::ptr_eq(read, surface))
    }

    /// Forgets the destination with every guess and pending key. What the
    /// engine learned stays until the next destination decides.
    fn release(&mut self) -> bool {
        let drawn = self.engine.overlay().is_some();
        if let Some(bound) = self.bound.take() {
            if let Some(last) = self.waiting.back() {
                self.unseen = Some((bound.destination.clone(), last.at));
            }
            self.place = Some(bound.destination);
        }
        self.engine.reset(true);
        self.waiting.clear();
        self.numbers.clear();
        self.composed = None;
        drawn
    }

    fn bind(&mut self, next: Bound) {
        if !self
            .place
            .as_ref()
            .is_some_and(|last| same_place(last, &next.destination))
        {
            self.engine.reset(false);
        }
        // A key that is still on its way will change the line: the engine
        // waits for its effect before it trusts what it reads.
        if let Some((sent, at)) = self.unseen.take()
            && same_place(&sent, &next.destination)
        {
            self.barrier_at(at);
        }
        self.fed = false;
        self.bound = Some(next);
    }

    fn feed(&mut self, live: &Live, herdr1: bool) -> bool {
        let (Some(bound), Some((surface, arrived)), false) = (&self.bound, &self.read, self.fed)
        else {
            return false;
        };
        let Some(reader) = Reader::new(surface, &bound.region, herdr1) else {
            return false;
        };
        let (hint, _) = hint(live, &bound.destination.target, herdr1);
        let arrived = *arrived;
        // A screen without cells leaves nothing to guess on, and draws nothing.
        let _ = self.engine.frame(arrived, &reader, hint);
        self.told = Told::of(hint);
        self.fed = true;
        self.stale();
        true
    }

    /// The program or its modes became known without a new screen: a program
    /// that asks for a secret has to silence the engine at once.
    fn tell(&mut self, live: &Live, herdr1: bool, now: Duration) -> bool {
        let Some(bound) = self.bound.as_ref().filter(|_| self.fed) else {
            return false;
        };
        let (hint, _) = hint(live, &bound.destination.target, herdr1);
        let told = Told::of(hint);
        if self.told == told {
            return false;
        }
        self.told = told;
        self.engine.hint(now, hint);
        self.stale();
        true
    }

    /// The server has had the first `commands` input commands of this
    /// connection, whether or not its screen shows them.
    fn receipt(&mut self, commands: u64, at: Duration) {
        self.receipts = true;
        let mut newest = None;
        while let Some(&(command, key)) = self.numbers.front()
            && command <= commands
        {
            newest = Some(key);
            self.numbers.pop_front();
        }
        if let Some(key) = newest {
            self.engine.received(at, key);
        }
    }

    /// The guess changed: the composed frame is out of date.
    fn stale(&mut self) {
        if let Some(composed) = &mut self.composed {
            composed.stale = true;
        }
    }

    /// Drops the keys the engine no longer waits for, oldest first.
    fn settle(&mut self) {
        match self.engine.waiting_since() {
            None => self.waiting.clear(),
            Some(since) => {
                while self.waiting.front().is_some_and(|key| key.at < since) {
                    self.waiting.pop_front();
                }
            }
        }
        let pending = u64::try_from(self.waiting.len()).unwrap_or(u64::MAX);
        let answered = self.engine.counters().keys.saturating_sub(pending);
        while self
            .numbers
            .front()
            .is_some_and(|&(_, key)| key <= answered)
        {
            self.numbers.pop_front();
        }
    }

    /// One input event was accepted for `destination`; `key` is what it
    /// types, if anything. Returns whether its result is drawn already.
    pub(crate) fn sent(
        &mut self,
        destination: &Destination,
        key: Option<&Key>,
        now: Instant,
    ) -> bool {
        if self.commands.0 != destination.generation {
            self.commands = (destination.generation, 0);
        }
        self.commands.1 += 1;
        let Some(key) = key else {
            return false;
        };
        let at = self.next_at(now);
        if !self.follows(destination) {
            self.unseen = Some((destination.clone(), at));
            self.unfollowed += 1;
            return false;
        }
        let drawn = self.engine.counters().drawn;
        self.give(at, key, true);
        if self.numbers.len() >= MAX_COMMANDS {
            self.numbers.pop_front();
        }
        self.numbers
            .push_back((self.commands.1, self.engine.counters().keys));
        self.engine.counters().drawn > drawn
    }

    /// Input that did not pass `sent` went to `destination`: a paste worker's,
    /// or the wheel. What it does to the line is not known.
    pub(crate) fn barrier(&mut self, destination: &Destination, now: Instant) {
        let at = self.next_at(now);
        if self.follows(destination) {
            self.barrier_at(at);
        } else {
            self.unseen = Some((destination.clone(), at));
        }
    }

    fn barrier_at(&mut self, at: Duration) {
        self.barriers += 1;
        self.give(at, &Key::Other, false);
    }

    fn give(&mut self, at: Duration, key: &Key, typed: bool) {
        self.engine.key(at, key);
        self.waiting.push_back(Waiting { at, typed });
        self.stale();
        self.settle();
    }

    fn follows(&self, destination: &Destination) -> bool {
        self.bound
            .as_ref()
            .is_some_and(|bound| bound.destination == *destination)
    }

    /// Two keys never share a time, so `settle` can tell them apart.
    fn next_at(&mut self, now: Instant) -> Duration {
        let at = self.at(now);
        self.waiting.back().map_or(at, |last| {
            at.max(last.at.saturating_add(Duration::from_nanos(1)))
        })
    }

    /// The frame to paint and to place the IME by: `live` with the guess
    /// patched in, or `live` itself when nothing is guessed on it.
    pub(crate) fn drawn(
        &mut self,
        live: Option<&Arc<PaneSurfaceFrame>>,
    ) -> Option<Arc<PaneSurfaceFrame>> {
        let live = live?;
        let (true, true, Some(overlay), Some(bound)) = (
            self.fed,
            self.shows(live),
            self.engine.overlay(),
            &self.bound,
        ) else {
            return Some(live.clone());
        };
        let guess = Guess {
            region: &bound.region,
            overlay,
            parked: self.engine.cursor_on_caret(),
        };
        Some(compose::compose(&mut self.composed, live, guess))
    }

    /// How long the oldest keystroke has waited. A barrier does not count:
    /// nobody typed it, and no receipt answers one on its own.
    fn waited(&self, now: Instant) -> Option<Duration> {
        let now = now.saturating_duration_since(self.origin?);
        let oldest = self.waiting.iter().find(|key| key.typed)?;
        Some(now.saturating_sub(oldest.at))
    }

    /// The characters nobody has confirmed, once the oldest has waited. All
    /// of them share that age: on a slow network a new character is marked
    /// at once instead of changing its look a moment after it appeared.
    pub(crate) fn marks(&self, now: Instant) -> Vec<Highlight> {
        let (Some(overlay), Some(bound)) = (self.engine.overlay(), &self.bound) else {
            return Vec::new();
        };
        if self.waited(now).is_none_or(|waited| waited < MARK_AFTER) {
            return Vec::new();
        }
        overlay
            .cells
            .iter()
            .filter(|cell| cell.unconfirmed)
            .filter_map(|cell| {
                let (column, row) = bound.region.global(cell.x, cell.y)?;
                Some(Highlight {
                    row,
                    columns: column..column.saturating_add(u16::from(cell.width)),
                    tint: Tint::Unconfirmed,
                })
            })
            .collect()
    }

    /// Typing that has waited too long for the server. Without a receipt
    /// count, a key that draws nothing may as well have been ignored by the
    /// program, so only a drawn guess counts as waiting then.
    pub(crate) fn unconfirmed(&self, now: Instant) -> Option<Unconfirmed> {
        let waited = self.waited(now)?;
        let drawn = self.engine.overlay().is_some();
        let keys = self.waiting.iter().filter(|key| key.typed).count();
        let unanswered = drawn || (self.receipts && !self.numbers.is_empty());
        (waited >= STALE_AFTER && keys > 0 && unanswered).then_some(Unconfirmed {
            keys: drawn.then_some(keys),
            waited,
        })
    }

    /// How long until the picture changes by time alone, if it does.
    pub(crate) fn next_change(&mut self, now: Instant) -> Option<Duration> {
        let at = self.at(now);
        let engine = self.engine.deadline().map(|due| due.saturating_sub(at));
        let shown = self.engine.overlay().is_some() || self.receipts;
        let look = self.waited(now).filter(|_| shown).map(|waited| {
            if waited < MARK_AFTER {
                MARK_AFTER - waited
            } else if waited < STALE_AFTER {
                STALE_AFTER - waited
            } else {
                // The status bar counts whole seconds.
                Duration::from_secs(waited.as_secs() + 1) - waited
            }
        });
        engine.into_iter().chain(look).min()
    }

    /// Counts since the last call, for the app's report.
    fn unreported(&mut self) -> Tally {
        let now = Tally::new(self.engine.counters(), self.barriers, self.unfollowed);
        let new = now.since(&self.reported);
        self.reported = now;
        new
    }
}

#[cfg(test)]
mod test_frames;
#[cfg(test)]
#[path = "predict/tests.rs"]
mod tests;
