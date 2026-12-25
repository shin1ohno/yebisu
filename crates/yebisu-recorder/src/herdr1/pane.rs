//! One pane as a sequence of events: what scrolled out once and in order, the
//! screen when it changed, and a `Gap` wherever that cannot be proven.

use super::{
    api::View,
    draw::{self, Drawing},
    history::{Found, Place, Tail, rows_after},
    recover::{self, Joint},
    row::Row,
    snapshot::Snapshot,
};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, PaintReason};

/// Rows that must have moved together for the old screen to count as seen to
/// its end.
const RUN: usize = 4;
/// An interruption in which a pane that shows next to nothing did not change.
const BRIEF: u64 = 30_000;

/// Bytes of history below which Herdr has not dropped any of it, at 8 bytes a
/// cell; its default limit is 10 MB.
pub const SURELY_KEPT: u64 = 4_000_000;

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

/// The end of what is recorded of a history.
#[derive(Debug, Clone)]
enum End {
    /// As this run read it.
    Read(Tail),
    /// The last rows of a recording that an earlier run made.
    Remembered(Vec<String>),
}

impl Default for End {
    fn default() -> Self {
        Self::Read(Tail::default())
    }
}

/// The recording's side of one pane.
#[derive(Debug, Default)]
pub struct Pane {
    /// When the pane was made.
    born: Moment,
    /// Set until the first look: what may be missing before it.
    before: Option<Before>,
    tail: End,
    shown: Option<Shown>,
    /// The history went while it was known: another screen took its place, or
    /// somebody cleared it. Which of them shows when history is there again.
    aside: Option<Aside>,
    /// What all of this was before the last look, in case it is not kept.
    undo: Option<Undo>,
}

#[derive(Debug)]
struct Undo {
    before: Option<Before>,
    /// `None` when the look left it as it was.
    tail: Option<End>,
    aside: Option<Aside>,
    at: Option<Moment>,
}

#[derive(Debug)]
struct Shown {
    rows: Vec<Row>,
    cols: u16,
    /// Lines ran through a screen that keeps no history.
    ran: bool,
    /// Everything up to here was read: when the look at it began.
    at: Moment,
}

impl Shown {
    /// Whether the snapshot starts with the lines of this screen, all but the
    /// last, which may have grown.
    fn leads(&self, snapshot: &Snapshot) -> bool {
        let last = self
            .rows
            .iter()
            .rposition(|row| !row.is_blank())
            .unwrap_or(0);
        let rows = rows_after(snapshot, Place { line: 0, skip: 0 });
        last > 0
            && self.rows[..last]
                .iter()
                .zip(&rows)
                .all(|(was, is)| was.same_text(is))
    }
}

#[derive(Debug, Clone)]
struct Aside {
    tail: End,
    from: Moment,
    to: Moment,
}

impl Aside {
    fn gap(&self) -> Gap {
        lost(GapCause::FellBehind, self.from, self.to)
    }
}

/// A gap of unknown size.
fn lost(cause: GapCause, from: Moment, to: Moment) -> Gap {
    Gap {
        cause,
        from: from.min(to),
        to,
        lines: None,
    }
}

const TOP: Place = Place { line: 0, skip: 0 };

impl End {
    fn is_empty(&self) -> bool {
        match self {
            Self::Read(tail) => tail.is_empty(),
            Self::Remembered(rows) => rows.is_empty(),
        }
    }

    /// The absolute row it ends at, if it was read as rows.
    fn base(&self) -> u64 {
        match self {
            Self::Read(tail) => tail.base(),
            Self::Remembered(_) => u64::MAX,
        }
    }

    /// Looks for it in the whole history. `brief`: next to no time passed.
    fn find(&self, snapshot: &Snapshot, brief: bool) -> Found {
        match self {
            Self::Read(tail) => tail.search(snapshot),
            Self::Remembered(rows) => match recover::join(rows, snapshot, brief) {
                Joint {
                    place,
                    proven: true,
                } => Found::One(place),
                Joint { place: TOP, .. } => Found::Nowhere,
                Joint { place, .. } => Found::Several(place),
            },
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
    pub fn found(before: Before, lines: Vec<String>) -> Self {
        Self {
            born: before.since,
            before: Some(before),
            tail: End::Remembered(lines),
            ..Self::default()
        }
    }

    /// The first row worth reading when `above` rows are above the screen, and
    /// whether a line is known to start there. `None` asks for everything.
    pub fn start(&self, above: u64, cols: u16) -> Option<u64> {
        let shown = self.shown.as_ref()?;
        let End::Read(tail) = &self.tail else {
            return None;
        };
        let steady = shown.cols == cols && self.aside.is_none() && above >= tail.base();
        steady.then(|| tail.start())
    }

    /// Whether the history may just have been cleared: the full screen of
    /// another program looks the same from here.
    pub fn wonders(&self, snapshot: &Snapshot) -> bool {
        let known = self.shown.is_some() && self.aside.is_none() && !self.tail.is_empty();
        known && snapshot.base == 0 && snapshot.screen.last().is_some_and(Row::is_blank)
    }

    /// The server lost its place: a new process holds the pane, or the link
    /// broke. What the recording ends with has to be found again.
    pub fn interrupted(&mut self, cause: GapCause) {
        if let Some(shown) = self.shown.take() {
            self.before = Some(Before {
                cause,
                since: shown.at,
                again: true,
            });
        }
    }

    /// The events of the last look were not kept: it did not happen.
    pub fn refused(&mut self) {
        let Some(undo) = self.undo.take() else {
            self.interrupted(GapCause::StorageFull);
            return;
        };
        self.shown = None;
        if let Some(tail) = undo.tail {
            self.tail = tail;
        }
        self.aside = undo.aside;
        self.before = undo.before.or(undo.at.map(|since| Before {
            cause: GapCause::StorageFull,
            since,
            again: true,
        }));
    }

    /// The rows the recording shows.
    pub fn rows(&self) -> &[Row] {
        self.shown.as_ref().map_or(&[], |shown| &shown.rows)
    }

    /// The last moment the pane was read.
    pub fn read_at(&self) -> Option<Moment> {
        self.shown.as_ref().map(|shown| shown.at)
    }

    /// The pane was looked at and nothing had changed.
    pub fn unchanged(&mut self, at: Moment) {
        if let Some(shown) = &mut self.shown {
            shown.at = shown.at.max(at);
        }
    }

    /// Whether the screen alone can say what changed: nothing scrolled, and
    /// the history is far too short for Herdr to have dropped rows of it.
    pub fn can_glance(&self, view: View, cols: u16) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| shown.cols == cols && shown.rows.len() == usize::from(view.rows))
            && view.above == self.tail.base()
            && !view.scrolled
            && (self.aside.is_none() || view.above == 0)
            && view.above.saturating_mul(8 * u64::from(cols)) < SURELY_KEPT
    }

    /// Takes a look at the screen alone. `None` when only the text can tell
    /// what it means: a row that may be part of a longer line, rows that moved,
    /// or a new screen.
    pub fn glance(&mut self, screen: &[Row], when: When) -> Option<Vec<Event>> {
        let shown = self.shown.as_ref()?;
        let blank = Row::default();
        let edge = usize::from(shown.cols).saturating_sub(1);
        let mut target = Vec::with_capacity(shown.rows.len());
        let mut changed = Vec::new();
        for (at, was) in shown.rows.iter().enumerate() {
            let is = screen.get(at).unwrap_or(&blank);
            if was.spans == is.spans {
                target.push(was.clone());
                continue;
            }
            let joined = at > 0 && shown.rows[at - 1].wrapped;
            if joined || was.wrapped || is.width() >= edge {
                return None;
            }
            changed.push(at);
            target.push(is.clone());
        }
        // Most of it is new: lines may be running through.
        if changed.len() * 2 > shown.rows.len() {
            return None;
        }
        let moved = changed.windows(3).any(|run| {
            words(&target[run[0]])
                && (1..shown.rows.len()).any(|by| {
                    run.iter().all(|at| {
                        shown
                            .rows
                            .get(at + by)
                            .is_some_and(|row| row.same_text(&target[*at]))
                    })
                })
        });
        if moved && self.tail.base() > 0 {
            return None;
        }
        let (gap, ran) = self.unseen(self.tail.base(), &target, false, when);
        let (cols, rows) = (shown.cols, shown.rows.len());
        let drawing = draw::draw(Some(&shown.rows), &target, cols, rows);
        let mut events: Vec<Event> = gap.map(Event::Gap).into_iter().collect();
        events.extend(
            drawing
                .into_iter()
                .flat_map(|drawing| paint(drawing, PaintReason::Redrawn)),
        );
        self.undo = Some(Undo {
            before: None,
            tail: None,
            aside: self.aside.clone(),
            at: self.read_at(),
        });
        self.shown = Some(Shown {
            rows: target,
            cols,
            ran,
            at: when.asked,
        });
        Some(events)
    }

    /// Takes a look at text and screen.
    pub fn look(&mut self, snapshot: &Snapshot, when: When) -> Result<Vec<Event>, Moved> {
        let size = (snapshot.cols, snapshot.rows);
        let resized = self
            .shown
            .as_ref()
            .is_none_or(|shown| (shown.cols, shown.rows.len()) != (size.0, size.1.into()));
        let aside = self.aside.clone();
        let (place, gap) = self.locate(snapshot, when)?;
        let target = rows_after(snapshot, place);
        let rows = usize::from(snapshot.rows);
        let (unseen, ran) = self.unseen(snapshot.base, &target, resized, when);
        let gap = gap.or(unseen);

        let mut events = Vec::new();
        let first = self.shown.is_none();
        if resized {
            events.push(Event::Size {
                cols: snapshot.cols,
                rows: snapshot.rows,
            });
        }
        events.extend(gap.map(Event::Gap));
        let shown = self.shown.as_ref().filter(|_| !resized);
        let drawing = draw::draw(
            shown.map(|shown| shown.rows.as_slice()),
            &target,
            snapshot.cols,
            rows,
        );
        let reason = match self.before {
            Some(before) if before.again => PaintReason::AttachedAgain,
            _ if first => PaintReason::Attached,
            _ => PaintReason::Redrawn,
        };
        events.extend(
            drawing
                .into_iter()
                .flat_map(|drawing| paint(drawing, reason)),
        );

        self.undo = Some(Undo {
            before: self.before.take(),
            tail: Some(std::mem::replace(
                &mut self.tail,
                End::Read(Tail::of(snapshot)),
            )),
            aside,
            at: self.read_at(),
        });
        self.shown = Some(Shown {
            rows: target[target.len() - rows..].to_vec(),
            cols: snapshot.cols,
            ran,
            at: when.asked,
        });
        Ok(events)
    }

    /// Where new text starts, and what may be missing before it.
    fn locate(&mut self, snapshot: &Snapshot, when: When) -> Result<(Place, Option<Gap>), Moved> {
        let at = when.at;
        if let Some(before) = self.before {
            return self.locate_again(snapshot, before, at);
        }
        let Some(shown) = &self.shown else {
            // Seen from its start. History that no longer fits is lost.
            let cut = snapshot.cut && snapshot.whole;
            let gap = cut.then(|| lost(GapCause::FellBehind, self.born, at));
            return Ok((TOP, gap));
        };
        let from = shown.at;
        if let Some(aside) = &self.aside {
            if snapshot.base == 0 {
                return Ok((TOP, None));
            }
            if !snapshot.whole {
                return Err(Moved);
            }
            // Lines that ran through the other screen to its last moment may
            // have gone on after the last look at it.
            let late = shown.ran.then(|| lost(GapCause::FellBehind, from, at));
            let answer = match aside.tail.find(snapshot, false) {
                Found::One(place) => (place, late),
                Found::Several(place) => (place, Some(aside.gap())),
                Found::Nowhere => (TOP, Some(aside.gap())),
            };
            self.aside = None;
            return Ok(answer);
        }
        if self.tail.is_empty() {
            if !snapshot.whole {
                return Err(Moved);
            }
            // The first history of a pane. A long one may have lost its start,
            // unless it begins with what the screen showed.
            let long = snapshot.depth.saturating_mul(8 * u64::from(snapshot.cols)) >= SURELY_KEPT;
            let cut = (snapshot.cut || long) && !shown.leads(snapshot);
            return Ok((TOP, cut.then(|| lost(GapCause::FellBehind, from, at))));
        }
        if let End::Read(tail) = &self.tail
            && snapshot.cols == shown.cols
            && snapshot.base >= tail.base()
            && let Some(place) = tail.in_place(snapshot)
        {
            return Ok((place, None));
        }
        let found = self.tail.find(snapshot, false);
        if let (false, Found::Nowhere | Found::Several(_)) = (snapshot.whole, found) {
            return Err(Moved);
        }
        Ok(match found {
            Found::One(place) => (place, None),
            _ if snapshot.base == 0 && !when.ordinary => {
                self.set_aside(from, at);
                (TOP, None)
            }
            Found::Several(place) => (place, Some(lost(GapCause::Unexplained, from, at))),
            Found::Nowhere => (TOP, Some(lost(GapCause::FellBehind, from, at))),
        })
    }

    /// After an interruption, or at the start.
    fn locate_again(
        &mut self,
        snapshot: &Snapshot,
        before: Before,
        at: Moment,
    ) -> Result<(Place, Option<Gap>), Moved> {
        if !snapshot.whole {
            return Err(Moved);
        }
        let unknown = lost(before.cause, before.since, at);
        let brief = at.since(before.since) < BRIEF;
        if snapshot.base > 0
            && let Some(aside) = self.aside.take()
        {
            // The other screen is gone as well, and what it showed last with it.
            let place = match aside.tail.find(snapshot, brief) {
                Found::One(place) | Found::Several(place) => place,
                Found::Nowhere => TOP,
            };
            let from = aside.from.min(unknown.from);
            return Ok((place, Some(Gap { from, ..unknown })));
        }
        if self.tail.is_empty() {
            return Ok((TOP, Some(unknown)));
        }
        Ok(match self.tail.find(snapshot, brief) {
            Found::One(place) => (
                place,
                Some(Gap {
                    lines: Some(0),
                    ..unknown
                }),
            ),
            Found::Several(place) => (place, Some(unknown)),
            Found::Nowhere => {
                if snapshot.base == 0 && self.aside.is_none() {
                    // It may stand behind a full-screen program.
                    self.set_aside(before.since, at);
                }
                (TOP, Some(unknown))
            }
        })
    }

    fn set_aside(&mut self, from: Moment, to: Moment) {
        self.aside = Some(Aside {
            tail: self.tail.clone(),
            from,
            to,
        });
    }

    /// A screen without history keeps nothing of what it scrolls away. When
    /// most of it was replaced and no part of it moved, more may have passed
    /// than was seen. Also says whether lines run through such a screen.
    fn unseen(&self, base: u64, target: &[Row], resized: bool, when: When) -> (Option<Gap>, bool) {
        let Some(shown) = self.shown.as_ref().filter(|_| !resized && base == 0) else {
            return (None, false);
        };
        // Rows that stand where they stood are the frame around what moves.
        let mut moved = Vec::new();
        let mut stayed = false;
        for (was, is) in shown.rows.iter().zip(target) {
            let text = was.text();
            // A command typed behind a prompt is still that prompt.
            stayed |= !was.is_blank() && is.text().starts_with(text.trim_end());
            if words(was) && !was.same_text(is) {
                moved.push(text);
            }
        }
        let now: Vec<String> = target
            .iter()
            .filter(|row| words(row))
            .map(Row::text)
            .collect();
        let run = RUN.min(moved.len()).max(1);
        let survived = moved.windows(run).any(|run| {
            now.windows(run.len()).any(|here| {
                run.iter()
                    .zip(here)
                    .all(|(a, b)| a.trim_end() == b.trim_end())
            })
        });
        let rows = shown.rows.len();
        let many = moved.len() >= (rows / 4).max(6);
        // A new screen that is full already, after more than one read: it may
        // have been full before.
        let full = !stayed && when.reads > 1 && now.len() * 2 >= rows;
        let gap = (!survived && (full || (many && !self.just_set_aside(when.at))))
            .then(|| lost(GapCause::FellBehind, shown.at, when.at));
        (gap, gap.is_some() || (survived && many))
    }

    fn just_set_aside(&self, at: Moment) -> bool {
        self.aside.as_ref().is_some_and(|aside| aside.to == at)
    }

    /// The pane is gone: what was never read of it is said.
    pub fn close(&mut self, cause: GapCause, at: Moment) -> Vec<Event> {
        let gap = match (&self.shown, self.before) {
            (Some(shown), _) => lost(cause, shown.at, at),
            (None, Some(before)) => lost(before.cause, before.since, at),
            (None, None) => lost(cause, self.born, at),
        };
        self.settle().into_iter().chain([Event::Gap(gap)]).collect()
    }

    /// Says only what waits for history to come back.
    pub fn settle(&mut self) -> Option<Event> {
        self.aside.take().map(|aside| Event::Gap(aside.gap()))
    }
}

/// Whether a row says something that tells it from the lines of a frame.
fn words(row: &Row) -> bool {
    row.chars().any(char::is_alphanumeric)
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
