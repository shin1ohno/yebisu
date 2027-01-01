//! One pane as a sequence of events: what scrolled out once and in order, the
//! screen when it changed, and a `Gap` wherever that cannot be proven.
//!
//! A look changes nothing here. It gives the events and a [`Next`], which
//! [`Pane::keep`] takes once all of the events are recorded.

use super::{
    api::View,
    draw::{self, Drawing},
    hidden::{Hidden, Seen, after_veil},
    history::{Placed, TOP, Tail, rows_new},
    ledger::{Ledger, Met, mark, marks},
    passing::{self, Sight},
    recover,
    row::{Row, VEIL},
    snapshot::Snapshot,
    stretch::{self, Stretch, gap},
};
use std::{collections::HashSet, sync::Arc};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, PaintReason};

/// Bytes of history below which Herdr has not dropped any of it, at 8 bytes a
/// cell; its default limit is 10 MB.
pub const SURELY_KEPT: u64 = 4_000_000;
/// Bytes that Herdr reads at once from a program.
const READ: u64 = 8192;
/// A drawing that shows nothing. A gap is always followed by a drawing: the
/// store keeps the two together, and waits for the second.
const STILL: &[u8] = b"\x1b[?25l";

/// Why the first look at a pane may not show everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Before {
    pub cause: GapCause,
    /// The last moment known to be complete, or the start of the pane.
    pub since: Moment,
    /// The recording goes on; it does not begin.
    pub again: bool,
}

/// When a look was taken.
#[derive(Debug, Clone, Copy)]
pub struct When {
    /// Everything before this moment is in it.
    pub asked: Moment,
    pub at: Moment,
    /// Reads of the program's output since the look before, as far as known.
    pub reads: u64,
    /// The screen without history is surely the ordinary one, not that of a
    /// full-screen program.
    pub ordinary: bool,
}

/// The history is not where it was: the whole of it has to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved;

/// Whether the recorded history may be another one by now. Only the whole
/// text tells; see [`super::ledger`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doubt {
    #[default]
    None,
    /// The program wrote enough for that many line breaks.
    Possible,
    /// It wrote about as much as the history holds.
    Likely,
}

/// What is recorded of a history.
#[derive(Debug, Clone)]
pub(super) enum End {
    /// As this run read it.
    Read(Ledger, Tail),
    /// The last rows of a recording that an earlier run made.
    Remembered(Vec<String>),
}

impl Default for End {
    fn default() -> Self {
        Self::Read(Ledger::default(), Tail::default())
    }
}

/// The recording's side of one pane.
#[derive(Debug, Default)]
pub struct Pane {
    /// When the pane was made.
    pub(super) born: Moment,
    /// Set until the first look: what may be missing before it.
    pub(super) before: Option<Before>,
    /// The owner excluded the pane: marks of what was recorded until then.
    /// Everything else there is when it ends is not for the recording.
    pub(super) excluded: Option<HashSet<u64>>,
    pub(super) end: Arc<End>,
    /// The recording that is taken up has hidden lines before its end.
    pub(super) sealed: bool,
    pub(super) now: Now,
}

/// What each look finds anew.
#[derive(Debug, Clone, Default)]
pub(super) struct Now {
    pub(super) shown: Option<Shown>,
    /// The history went while it was known: another screen took its place, or
    /// somebody cleared it. Which of them shows when history is there again.
    pub(super) aside: Option<Aside>,
    /// Up to here the whole history is surely the recorded one.
    sure: Moment,
    doubt: Doubt,
    pub(super) hidden: Arc<Hidden>,
    /// A full-screen program stands before lines that were written, at least in
    /// part, while the pane was excluded. All that is known of them is what was
    /// recorded before that.
    pub(super) veiled: Option<Arc<HashSet<u64>>>,
    /// It showed something already.
    started: bool,
    /// The most lines there were, with those above the screen, since any are
    /// hidden: below that a program may draw hidden ones again.
    lines: usize,
    stretch: Option<Stretch>,
}

#[derive(Debug, Clone)]
pub(super) struct Shown {
    pub(super) rows: Arc<Vec<Row>>,
    pub(super) cols: u16,
    /// Lines ran through a screen that keeps no history.
    pub(super) ran: bool,
    /// Everything up to here was read: when the look at it began.
    pub(super) at: Moment,
}

#[derive(Debug, Clone)]
pub(super) struct Aside {
    pub(super) end: Arc<End>,
    /// What was on the screen below it.
    pub(super) screen: Arc<Vec<Row>>,
    pub(super) from: Moment,
    pub(super) to: Moment,
    /// It was cleared. Only a program that draws it again, and was seen in
    /// the middle of that, brings it back.
    pub(super) cleared: bool,
    /// The gap is in the recording.
    pub(super) said: bool,
}

impl Aside {
    /// The time in which it went: lines may have come before that no look saw.
    pub(super) fn unsaid(&self) -> Option<Gap> {
        (!self.said).then(|| gap(GapCause::FellBehind, self.from, self.to))
    }

    /// Whether a screen shows nothing but a part of it: the program was seen
    /// while it draws all of it again.
    fn has<'a>(&self, rows: impl Iterator<Item = &'a Row>) -> bool {
        let End::Read(ledger, _) = &*self.end else {
            return false;
        };
        let mut known: HashSet<u64> = ledger.marks().iter().copied().collect();
        known.extend(marks(&lines_of(self.screen.iter())));
        let marks = marks(&lines_of(rows));
        marks.iter().all(|mark| *mark == 0 || known.contains(mark))
    }
}

/// What a look found: the events for the recording, and the state after them.
#[derive(Debug)]
pub struct Step {
    pub events: Vec<Event>,
    pub next: Next,
}

/// The state of a pane once the events of a look are recorded.
#[derive(Debug)]
pub struct Next {
    end: NextEnd,
    now: Now,
}

#[derive(Debug)]
enum NextEnd {
    Same,
    More(Ledger, Tail),
    New(End),
}

impl End {
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::Read(ledger, _) => ledger.is_empty(),
            Self::Remembered(rows) => rows.is_empty(),
        }
    }

    /// The absolute row it ends at, if it was read as rows.
    fn base(&self) -> u64 {
        match self {
            Self::Read(_, tail) => tail.base(),
            Self::Remembered(_) => u64::MAX,
        }
    }

    /// Looks for it in the whole history.
    pub(super) fn meet(&self, snapshot: &Snapshot, marks: &[u64], may_drop: bool) -> Met {
        match self {
            Self::Read(ledger, _) => ledger.meet(snapshot, marks, may_drop),
            Self::Remembered(rows) => match recover::join(rows, snapshot) {
                joint if joint.proven => Met::Goes(joint.place),
                joint if joint.place == TOP => Met::Other,
                joint => Met::Perhaps {
                    place: joint.place,
                    gone: 0,
                },
            },
        }
    }

    /// Whether finding it again proves that nothing came between.
    pub(super) fn is_proof(&self) -> bool {
        match self {
            Self::Read(ledger, _) => ledger.is_proof(),
            Self::Remembered(_) => true,
        }
    }

    fn marks(&self) -> Vec<u64> {
        match self {
            Self::Read(ledger, _) => ledger.marks().to_vec(),
            Self::Remembered(rows) => marks(rows),
        }
    }
}

impl Pane {
    /// A pane seen from its first moment on.
    pub fn new(born: Moment) -> Self {
        Self {
            born,
            ..Self::default()
        }
    }

    /// A pane that ran before the first look at it. `lines` are the last ones
    /// an earlier recording of it holds.
    pub fn found(before: Before, mut lines: Vec<String>) -> Self {
        let open = after_veil(&lines).map(<[String]>::to_vec);
        let sealed = open.is_some();
        lines = open.unwrap_or(lines);
        Self {
            born: before.since,
            before: Some(before),
            end: Arc::new(End::Remembered(lines)),
            sealed,
            now: Now {
                started: true,
                ..Now::default()
            },
            ..Self::default()
        }
    }

    /// Takes the pane up again after the sink refused an event. `lines` are
    /// what it says it has.
    pub fn take_up(&mut self, before: Before, lines: Vec<String>) {
        let hidden = std::mem::take(&mut self.now.hidden);
        let born = self.born;
        *self = Self::found(before, lines);
        (self.now.hidden, self.born) = (hidden, born);
    }

    /// The first row worth reading when `above` rows are above the screen, and
    /// whether a line is known to start there. `None` asks for everything.
    pub fn start(&self, above: u64, cols: u16) -> Option<u64> {
        let shown = self.now.shown.as_ref()?;
        let End::Read(_, tail) = &*self.end else {
            return None;
        };
        let steady = shown.cols == cols && self.now.aside.is_none() && above >= tail.base();
        steady.then(|| tail.start())
    }

    /// Whether the history may just have been cleared: the full screen of
    /// another program looks the same from here.
    pub fn wonders(&self, snapshot: &Snapshot) -> bool {
        let known = self.now.shown.is_some() && self.now.aside.is_none() && !self.end.is_empty();
        (known || self.sealed || self.excluded.is_some() || self.now.veiled.is_some())
            && snapshot.base == 0
            && snapshot.screen.last().is_some_and(Row::is_blank)
    }

    /// Whether a look at the whole history is due, and how long it was not
    /// compared. `reads` came since the last look.
    pub fn doubt(&self, reads: u64) -> (Doubt, Moment) {
        (self.now.doubt.max(self.doubt_after(reads)), self.now.sure)
    }

    /// Whether the last look left a doubt about the recorded history.
    pub fn is_in_doubt(&self) -> bool {
        self.now.doubt != Doubt::None
    }

    /// Characters of the recorded history.
    pub fn ink(&self) -> u64 {
        match &*self.end {
            End::Read(ledger, _) => ledger.ink(),
            End::Remembered(_) => 0,
        }
    }

    /// To be cleared and drawn again at the same height, a history takes at
    /// least a line break for each row.
    fn doubt_after(&self, reads: u64) -> Doubt {
        let End::Read(ledger, tail) = &*self.end else {
            return Doubt::None;
        };
        let bytes = reads.saturating_mul(READ);
        if reads == 0 || tail.base() == 0 || bytes < tail.base() {
            Doubt::None
        } else if bytes < ledger.ink() / 2 {
            Doubt::Possible
        } else {
            Doubt::Likely
        }
    }

    /// The server lost its place: a new process holds the pane, or the link
    /// broke. What the recording ends with has to be found again.
    pub fn interrupted(&mut self, cause: GapCause) {
        if let Some(shown) = self.now.shown.take() {
            // Losses that wait to be said are said on their own: proof that
            // nothing was missed from here on is none for them.
            let since = self.sure_until(shown.at);
            self.before = Some(Before {
                cause,
                since,
                again: true,
            });
        }
    }

    /// Up to when the whole history is surely the recorded one; `at` when there
    /// is no doubt about it.
    fn sure_until(&self, at: Moment) -> Moment {
        let doubt = (self.now.doubt != Doubt::None).then_some(self.now.sure);
        doubt.map_or(at, |sure| at.min(sure))
    }

    /// From when on something may be missing that no event says yet; `at` when
    /// all is said.
    pub(super) fn unsaid_from(&self, at: Moment) -> Moment {
        let stretch = self.now.stretch.as_ref().and_then(Stretch::unsaid);
        let sure = self.sure_until(at);
        stretch.map_or(sure, |from| sure.min(from))
    }

    /// Until when everything it showed is in the recording, or declared there.
    pub fn heard(&self) -> Option<Moment> {
        let until = self.unsaid_from(self.now.shown.as_ref()?.at);
        let aside = self.now.aside.as_ref().and_then(Aside::unsaid);
        Some(aside.map_or(until, |gap| until.min(gap.from)))
    }

    /// Whether lines were lost when a full-screen program began shows when it
    /// ends. One that runs for long is not waited for: until then a crash would
    /// put all of its time into a gap.
    pub fn say_aside(&self, at: Moment) -> Option<Step> {
        const LONG: u64 = 600_000;
        let mut now = self.now.clone();
        let aside = now.aside.as_mut()?;
        let gap = aside.unsaid().filter(|gap| at.since(gap.to) >= LONG)?;
        aside.said = true;
        let end = NextEnd::Same;
        Some(Step {
            events: told([gap]),
            next: Next { end, now },
        })
    }

    /// The owner excludes the pane from here on. Nothing that is shown until
    /// the next look may get into the recording.
    pub fn exclude(&mut self) {
        let mut public: HashSet<u64> = self.end.marks().into_iter().collect();
        let aside = self.now.aside.take();
        if let Some(aside) = &aside {
            public.extend(aside.end.marks());
        }
        if let Some(shown) = &self.now.shown {
            public.extend(lines_of(shown.rows.iter()).iter().map(|line| mark(line)));
        }
        if let Some(known) = &self.excluded {
            public.extend(known);
        }
        // What an earlier exclusion hides is in the history as well.
        public.retain(|mark| !self.now.hidden.knows(*mark));
        self.excluded = Some(public);
        self.interrupted(GapCause::Paused);
        let before = self.before.get_or_insert(Before {
            cause: GapCause::Paused,
            since: self.born,
            again: false,
        });
        before.cause = GapCause::Paused;
        before.since = aside.map_or(before.since, |aside| before.since.min(aside.from));
    }

    /// What nobody read before the exclusion that began at `at`. It is said
    /// now: the recorder or the pane may end before the exclusion does.
    pub fn unread(&self, at: Moment) -> Vec<Event> {
        let since = self.before.map_or(self.born, |before| before.since);
        told([gap(GapCause::FellBehind, self.unsaid_from(since), at)])
    }

    /// That is in the recording.
    pub fn said_until(&mut self, at: Moment) {
        if let Some(before) = &mut self.before {
            before.since = at;
        }
        self.now.stretch = None;
    }

    /// The sink lost what it took after `since`, while the pane is excluded.
    pub fn lost_since(&mut self, since: Moment) {
        if let Some(before) = &mut self.before {
            before.since = before.since.min(since);
        }
    }

    /// Nothing was recorded yet when the sink refused.
    pub fn never_kept(&mut self) {
        self.now = Now::default();
        self.before.get_or_insert(Before {
            cause: GapCause::StorageFull,
            since: self.born,
            again: true,
        });
    }

    /// Whether what it shows is not for the recording.
    pub fn is_excluded(&self) -> bool {
        self.excluded.is_some()
    }

    /// The rows the recording shows.
    pub fn rows(&self) -> &[Row] {
        self.now.shown.as_ref().map_or(&[], |shown| &shown.rows)
    }

    /// The last moment the pane was read.
    pub fn read_at(&self) -> Option<Moment> {
        self.now.shown.as_ref().map(|shown| shown.at)
    }

    /// The pane was looked at and nothing had changed.
    pub fn unchanged(&mut self, at: Moment) {
        if let Some(shown) = &mut self.now.shown {
            shown.at = shown.at.max(at);
            if self.now.doubt == Doubt::None {
                self.now.sure = self.now.sure.max(at);
            }
        }
    }

    /// Whether the screen alone can say what changed: nothing scrolled, and
    /// the history is far too short for Herdr to have dropped rows of it.
    pub fn can_glance(&self, view: View, cols: u16) -> bool {
        let End::Read(ledger, tail) = &*self.end else {
            return false;
        };
        self.now
            .shown
            .as_ref()
            .is_some_and(|shown| shown.cols == cols && shown.rows.len() == usize::from(view.rows))
            && view.above == tail.base()
            && !view.scrolled
            && (self.now.aside.is_none() || view.above == 0)
            && !self.now.hidden.reaches_below(ledger.len())
            && view.above.saturating_mul(8 * u64::from(cols)) < SURELY_KEPT
    }

    /// Takes a look at the screen alone. `None` when only the text can tell
    /// what it means: a row that may be part of a longer line, rows that moved,
    /// or a new screen.
    pub fn glance(&self, screen: &[Row], when: When) -> Option<Step> {
        let shown = self.now.shown.as_ref()?;
        let blank = Row::default();
        let edge = usize::from(shown.cols).saturating_sub(1);
        let mut target = Vec::with_capacity(shown.rows.len());
        let mut changed = Vec::new();
        for (at, was) in shown.rows.iter().enumerate() {
            let is = screen.get(at).unwrap_or(&blank);
            let row = if was.spans == is.spans { was } else { is };
            if was.spans != is.spans {
                let joined = at > 0 && shown.rows[at - 1].wrapped;
                let hides = || self.now.hidden.knows(mark(&is.text()));
                if joined || was.wrapped || is.width() >= edge || hides() {
                    return None;
                }
                changed.push(at);
            }
            target.push(Placed {
                line: 0,
                before: 0,
                row: row.clone(),
            });
        }
        // Most of it is new: lines may be running through.
        if changed.len() * 2 > shown.rows.len() {
            return None;
        }
        let moved = changed.windows(3).any(|run| {
            passing::words(&target[run[0]].row)
                && (1..shown.rows.len()).any(|by| {
                    run.iter().all(|at| {
                        let row = shown.rows.get(at + by);
                        row.is_some_and(|row| row.same_text(&target[*at].row))
                    })
                })
        });
        if moved && self.end.base() > 0 {
            return None;
        }
        let mut now = self.now.clone();
        if self.now.aside.is_none() {
            self.trust(&mut now, when);
        }
        let events = self.draw(&mut now, target, None, when, shown.cols, shown.rows.len());
        let end = NextEnd::Same;
        Some(Step {
            events,
            next: Next { end, now },
        })
    }

    /// Takes a look at text and screen.
    pub fn look(&self, snapshot: &Snapshot, when: When) -> Result<Step, Moved> {
        let (cols, rows) = (snapshot.cols, usize::from(snapshot.rows));
        let all = if snapshot.whole {
            marks(&snapshot.lines)
        } else {
            Vec::new()
        };
        let found = self.locate(snapshot, &all, when)?;
        let mut target = rows_new(snapshot, &found.new);
        let mut now = self.now.clone();
        let anew = found.hidden.is_some();
        if let Some(hidden) = found.hidden {
            now.hidden = Arc::new(hidden);
        }
        if found.aside.is_some() {
            now.hidden.anywhere(snapshot).veil(snapshot, 0, &mut target);
        } else {
            let seen = self.seen(anew);
            if let Some(hidden) = now.hidden.follow(snapshot, found.first, &seen) {
                now.hidden = Arc::new(hidden);
            }
            now.hidden.veil(snapshot, found.first, &mut target);
        }
        if !now.hidden.is_empty() {
            now.lines = now.lines.max(found.first + snapshot.lines.len());
        }
        now.aside = found.aside;
        now.veiled = found.veiled;
        let end = if let Some(known) = found.part {
            self.trust(&mut now, when);
            NextEnd::More(Ledger::after_lines(snapshot, known), Tail::of(snapshot))
        } else {
            (now.sure, now.doubt) = (when.asked, Doubt::None);
            NextEnd::New(End::Read(Ledger::of(snapshot, &all), Tail::of(snapshot)))
        };
        let told = Told {
            gap: found.gap,
            lost: found.lost,
            history: snapshot.base > 0,
        };
        let events = self.draw(&mut now, target, Some(told), when, cols, rows);
        Ok(Step {
            events,
            next: Next { end, now },
        })
    }

    /// What was there at the last look, for lines that must stay hidden.
    /// `anew`: their places are from this look.
    fn seen(&self, anew: bool) -> Seen {
        let from = match &*self.end {
            End::Read(ledger, _) if !anew => ledger.len(),
            _ => 0,
        };
        let shown = self.now.shown.as_ref();
        let marks = shown.filter(|_| !self.now.hidden.is_empty()).map(|shown| {
            let lines = lines_of(shown.rows.iter());
            lines.iter().map(|line| mark(line)).collect()
        });
        Seen {
            from,
            // After an interruption nobody knows what was drawn again.
            lines: shown.map_or(usize::MAX, |_| self.now.lines),
            shown: marks.unwrap_or_default(),
        }
    }

    /// Takes over what a look found, now that its events are recorded.
    pub fn keep(&mut self, next: Next) {
        self.before = None;
        self.excluded = None;
        self.sealed = false;
        match next.end {
            NextEnd::Same => {}
            NextEnd::New(end) => self.end = Arc::new(end),
            NextEnd::More(more, tail) => {
                // Nobody else holds it, unless it stands aside as well.
                if let End::Read(ledger, last) = Arc::make_mut(&mut self.end) {
                    ledger.append(more);
                    *last = tail;
                }
            }
        }
        self.now = next.now;
    }

    /// Only a part of the history was read.
    fn trust(&self, now: &mut Now, when: When) {
        now.doubt = now.doubt.max(self.doubt_after(when.reads));
        if now.doubt == Doubt::None {
            now.sure = when.asked;
        }
    }

    /// The events that turn what the recording shows into `target`. `told` is
    /// what the text said; `None` after a look at the screen alone.
    fn draw(
        &self,
        now: &mut Now,
        target: Vec<Placed>,
        told: Option<Told>,
        when: When,
        cols: u16,
        rows: usize,
    ) -> Vec<Event> {
        let shown = self.now.shown.as_ref();
        let size = shown.map(|shown| (shown.cols, shown.rows.len()));
        let resized = size != Some((cols, rows));
        let told = told.unwrap_or(Told {
            gap: None,
            lost: None,
            history: self.end.base() > 0,
        });
        // The text says what a history that comes back or was cleared means.
        let returned = self.now.aside.is_some() && now.aside.is_none();
        let went = self.now.aside.is_none() && now.aside.is_some();
        let cleared = now.aside.as_mut().filter(|aside| aside.cleared);
        let waits = cleared.is_some_and(|aside| {
            let screen = || {
                target[target.len() - rows..]
                    .iter()
                    .map(|placed| &placed.row)
            };
            let waits = if went {
                aside.has(screen())
            } else {
                shown.is_some_and(|shown| aside.has(shown.rows.iter()))
            };
            if waits {
                aside.to = when.at;
            }
            waits
        });
        let passed = shown.filter(|_| !returned && !waits).map(|shown| {
            let sight = Sight {
                was: &shown.rows,
                now: &target,
                rows,
                resized,
                history: told.history,
                entered: went,
                reads: when.reads,
                started: self.now.started,
            };
            (sight.judge(), shown.at)
        });
        let (passed, since) = passed.unwrap_or_default();
        let since = told.lost.or(passed.lost.then_some(since));
        let mut gaps: Vec<Gap> = Vec::new();
        if let Some(gap) = told.gap {
            gaps.extend(stretch::end(&mut now.stretch));
            gaps.push(gap);
        }
        if told.gap.is_none() || told.lost.is_some() {
            let lost = since.map(|from| (from, when.at));
            gaps.extend(stretch::follow(&mut now.stretch, lost, when.at));
        }

        let target: Vec<Row> = target.into_iter().map(|placed| placed.row).collect();
        let was = shown.filter(|_| !resized).map(|shown| &shown.rows[..]);
        let mut drawing = draw::draw(was, &target, cols, rows);
        if drawing.as_ref().is_some_and(|drawing| drawing.fresh) && !now.hidden.is_empty() {
            // The drawing starts anew, but the hidden lines are still there.
            let veil = std::iter::once(Row::plain(VEIL, false));
            let target: Vec<Row> = veil.chain(target.iter().cloned()).collect();
            drawing = draw::draw(None, &target, cols, rows);
        }
        let reason = match self.before {
            Some(before) if before.again => PaintReason::AttachedAgain,
            _ if shown.is_none() => PaintReason::Attached,
            _ => PaintReason::Redrawn,
        };
        let mut events = Vec::new();
        if let (true, Ok(rows)) = (resized, u16::try_from(rows)) {
            events.push(Event::Size { cols, rows });
        }
        let said = !gaps.is_empty();
        events.extend(gaps.into_iter().map(Event::Gap));
        match drawing {
            Some(drawing) => events.extend(paint(drawing, reason)),
            None if said => events.push(Event::Output(STILL.to_vec())),
            None => {}
        }
        now.started |= told.history || !target.iter().all(Row::is_blank);
        now.shown = Some(Shown {
            rows: Arc::new(target[target.len() - rows..].to_vec()),
            cols,
            ran: passed.runs,
            at: when.asked,
        });
        events
    }

    /// The program rests: what waited for more of its output, to be recorded
    /// now.
    pub fn rest(&self) -> Option<Step> {
        self.now.shown.as_ref()?;
        let mut now = self.now.clone();
        let cleared = now.aside.take_if(|aside| aside.cleared);
        let gaps = stretch::end(&mut now.stretch).into_iter();
        let events = told(gaps.chain(cleared.and_then(|aside| aside.unsaid())));
        let end = NextEnd::Same;
        let next = Next { end, now };
        (!events.is_empty()).then_some(Step { events, next })
    }

    /// The pane is gone, or nobody looks at it from now on: what was never read
    /// of it.
    pub fn close(&mut self, cause: GapCause, at: Moment) -> Vec<Gap> {
        let mut gaps = self.settle();
        gaps.push(match (&self.now.shown, self.before) {
            (Some(shown), _) => gap(cause, self.unsaid_from(shown.at), at),
            (None, Some(before)) => gap(before.cause, before.since, at),
            (None, None) => gap(cause, self.born, at),
        });
        gaps
    }

    /// Nobody looks at it from now on, after it was read to its end.
    pub fn part(&mut self) -> Vec<Event> {
        let mut events = told(self.settle());
        // The next run starts from the moment of this event.
        events.push(Event::Compared {
            rows: u16::try_from(self.rows().len()).unwrap_or(u16::MAX),
            differed: 0,
        });
        events
    }

    /// Whether everything up to `at` was read and compared.
    pub fn is_read(&self, at: Moment) -> bool {
        self.now.doubt == Doubt::None && self.read_at().is_some_and(|read| read >= at)
    }

    /// What waits, for more output or for a history to come back.
    fn settle(&mut self) -> Vec<Gap> {
        let aside = self.now.aside.take().and_then(|aside| aside.unsaid());
        let gaps = stretch::end(&mut self.now.stretch).into_iter();
        gaps.chain(aside).collect()
    }
}

/// What the text of a snapshot said about the way to it.
struct Told {
    gap: Option<Gap>,
    lost: Option<Moment>,
    history: bool,
}

/// Gaps that no drawing follows by itself.
pub fn told(gaps: impl IntoIterator<Item = Gap>) -> Vec<Event> {
    let mut events: Vec<Event> = gaps.into_iter().map(Event::Gap).collect();
    if !events.is_empty() {
        events.push(Event::Output(STILL.to_vec()));
    }
    events
}

/// Rows as the lines they make up.
fn lines_of<'a>(rows: impl Iterator<Item = &'a Row>) -> Vec<String> {
    let mut lines = vec![String::new()];
    for row in rows {
        if let Some(line) = lines.last_mut() {
            line.extend(row.chars());
        }
        if !row.wrapped {
            lines.push(String::new());
        }
    }
    lines
}

fn paint(drawing: Drawing, reason: PaintReason) -> Vec<Event> {
    let fresh = drawing.fresh;
    let mut pieces = drawing.pieces.into_iter();
    let first = pieces.next().unwrap_or_default();
    let first = if fresh {
        Event::Paint {
            reason,
            bytes: first,
        }
    } else {
        Event::Output(first)
    };
    std::iter::once(first)
        .chain(pieces.map(Event::Output))
        .collect()
}

#[cfg(test)]
#[path = "pane_tests.rs"]
mod tests;
