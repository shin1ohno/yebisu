//! The events of one terminal, read once and kept as the few facts a report
//! needs. Output itself is not kept: only when something was drawn.

use super::{
    naming,
    source::{Known, Standing},
    told::Told,
    words,
};
use crate::model::{
    Entry, Event, Foreground, Gap, GapCause, Moment, PaintReason, Place, Status, TerminalUid,
};
use std::rc::Rc;

/// Drawing that pauses for less than this is one stretch.
const JOIN_MS: u64 = 60_000;
/// How long after a change a program is given to draw what it means.
const SETTLE_MS: u64 = 10_000;
/// How finely moments can be turned back into places.
const SLOT_MS: u64 = 250;
/// Changes of one kind kept of one terminal. A program that flickers all night
/// makes more; then the older half is thinned to what stood for a while.
pub(super) const MAX_CHANGES: usize = 40_000;
/// Gaps kept one by one; later ones widen the last of their cause, for a gap is
/// never left out.
const MAX_GAPS: usize = 2_000;
/// Characters of a message, a title or a word of a command line: more than any
/// statement shows. What a program sends beyond it is not kept.
const MAX_WORDS: usize = 200;
const MAX_ARGUMENTS: usize = 64;

#[derive(Debug)]
pub(super) struct History {
    pub known: Known,
    /// The first and the last moment of the night it existed in.
    pub from: Moment,
    pub to: Moment,
    /// It was started during the night, so all of its output is the night's.
    pub fresh: bool,
    /// The first drawing of a terminal that is older than the night, or than
    /// its recording: what it shows may have happened days ago.
    pub old: Option<Place>,
    pub changes: Vec<Change>,
    pub programs: Vec<Program>,
    pub titles: Vec<(Place, String)>,
    /// Its width from each of these moments on.
    widths: Vec<(Place, u16)>,
    pub gaps: Vec<Gap>,
    /// How it ended, unless something followed.
    pub ended: Option<End>,
    /// Stretches in which something was drawn.
    pub shown: Vec<Stretch>,
    /// It existed before the night, or before it was recorded.
    pub standing: Standing,
    /// What the records of its agents say.
    pub told: Option<Told>,
    /// Git tells what was committed here, and nothing else does.
    pub counted: bool,
    slots: Vec<(Moment, u64)>,
}

/// The program's status from here on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Change {
    pub place: Place,
    /// The entry before it: the screen a program left when it went away.
    pub before: Place,
    /// Shared, for a program says the same few things all night.
    pub status: Option<Rc<Status>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Program {
    pub place: Place,
    pub program: Option<Rc<Foreground>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct End {
    pub place: Place,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stretch {
    pub first: Place,
    pub last: Place,
}

/// Takes the entries of one terminal in order.
pub(super) struct Reader {
    history: History,
    ink: Ink,
    /// When everything was drawn anew.
    painted: Option<Moment>,
    last: Option<Place>,
}

impl Reader {
    pub fn new(known: Known, standing: Standing, from: Moment, to: Moment) -> Self {
        let fresh = known.record.created > from;
        let from = from.max(known.record.created).min(to);
        Self {
            history: History {
                known,
                from,
                to,
                fresh,
                old: None,
                changes: Vec::new(),
                programs: Vec::new(),
                titles: Vec::new(),
                widths: Vec::new(),
                gaps: Vec::new(),
                ended: None,
                shown: Vec::new(),
                standing,
                told: None,
                counted: false,
                slots: Vec::new(),
            },
            ink: Ink::default(),
            painted: None,
            last: None,
        }
    }

    pub fn take(&mut self, entry: &Entry) {
        let place = Place {
            uid: self.history.known.uid,
            at: entry.at,
            seq: entry.seq,
        };
        let before = self.last.replace(place).unwrap_or(place);
        // Numbers have no holes: a hole is a file that is lost or damaged.
        if entry.seq > before.seq.saturating_add(1) {
            self.gap(Gap {
                cause: GapCause::Unexplained,
                from: before.at,
                to: entry.at,
                lines: None,
            });
        }
        self.slot(place);
        let history = &mut self.history;
        // A drawing goes on in the output of the same moment. The program did not
        // print that now.
        self.painted = self.painted.filter(|painted| *painted == entry.at);
        match &entry.event {
            Event::Record(record) => {
                history.known.record = (**record).clone();
                history.ended = None;
            }
            Event::Output(bytes) => {
                if self.painted.is_some() {
                    history.old = history.old.map(|_| place);
                } else if self.ink.draws(bytes) {
                    self.show(place);
                }
            }
            // The core dropped output, so there was some.
            Event::Paint {
                reason: PaintReason::FellBehind,
                ..
            } => {
                self.painted = Some(entry.at);
                self.show(place);
            }
            // What it had drawn before the recording began, no later than now.
            Event::Paint {
                reason: PaintReason::Attached,
                bytes,
            } => {
                self.painted = Some(entry.at);
                if !history.fresh {
                    history.old = Some(place);
                }
                if Ink::default().draws(bytes) {
                    self.show(place);
                }
            }
            Event::Paint { reason, .. } => {
                if *reason != PaintReason::Keyframe {
                    self.painted = Some(entry.at);
                }
            }
            Event::Status(status) => {
                let status = status.as_deref().map(short_status);
                let known = history.changes.iter().rev().take(4);
                let known = known.map(|change| &change.status).collect::<Vec<_>>();
                // Saying the same again changes nothing.
                if known
                    .first()
                    .is_some_and(|last| last.as_deref() == status.as_ref())
                {
                    return;
                }
                let same = known
                    .into_iter()
                    .flatten()
                    .find(|one| Some(&***one) == status.as_ref());
                let status = same.cloned().or_else(|| status.map(Rc::new));
                history.changes.push(Change {
                    place,
                    before,
                    status,
                });
                thin(&mut history.changes, |change| change.place.at);
            }
            Event::Foreground(program) => {
                let program = program.as_deref().map(short_program);
                let last = history.programs.last().map(|last| last.program.as_deref());
                if last != Some(program.as_ref()) {
                    let program = program.map(Rc::new);
                    history.programs.push(Program { place, program });
                    thin(&mut history.programs, |program| program.place.at);
                }
            }
            Event::Title(title) => {
                // Agents turn a spinner in front of it.
                let title = words::clip(naming::without_spinner(title), MAX_WORDS);
                if history.titles.last().is_none_or(|(_, last)| last != title) {
                    history.titles.push((place, title.to_owned()));
                    thin(&mut history.titles, |(place, _)| place.at);
                }
            }
            Event::Size { cols, .. } => {
                if history.widths.last().is_none_or(|(_, last)| last != cols) {
                    history.widths.push((place, *cols));
                    thin(&mut history.widths, |(place, _)| place.at);
                }
            }
            Event::Gap(gap) => self.gap(*gap),
            Event::Ended {
                code,
                signal,
                reason,
            } => {
                history.ended = Some(End {
                    place,
                    code: *code,
                    signal: *signal,
                    reason: words::clip(reason, MAX_WORDS).to_owned(),
                });
            }
            Event::Turn(_)
            | Event::Paused
            | Event::Resumed
            | Event::Clock(_)
            | Event::Compared { .. } => {}
        }
    }

    /// What was read so far.
    pub fn so_far(&self) -> &History {
        &self.history
    }

    pub fn finish(mut self) -> History {
        if let Some(end) = &self.history.ended {
            self.history.to = end.place.at;
        }
        self.history
    }

    /// The recording exists and cannot be read from the last entry on.
    pub fn broken(&mut self) {
        self.gap(Gap {
            cause: GapCause::Unexplained,
            from: self.last.map_or(self.history.from, |place| place.at),
            to: self.history.to,
            lines: None,
        });
    }

    fn gap(&mut self, gap: Gap) {
        // A history replayed after the interruption covered it whole.
        if gap.lines == Some(0) {
            return;
        }
        let from = gap.from.max(self.history.from);
        let to = gap.to.min(self.history.to);
        if to < from {
            return;
        }
        let gaps = &mut self.history.gaps;
        if gaps.len() >= MAX_GAPS
            && let Some(last) = gaps.iter_mut().rev().find(|last| last.cause == gap.cause)
        {
            last.from = last.from.min(from);
            last.to = last.to.max(to);
            last.lines = last.lines.zip(gap.lines).map(|(a, b)| a.saturating_add(b));
            return;
        }
        let gap = Gap { from, to, ..gap };
        if !gaps.last_mut().is_some_and(|last| last.take_in(&gap)) {
            gaps.push(gap);
        }
    }

    fn slot(&mut self, place: Place) {
        let slot = place.at.0 / SLOT_MS;
        match self.history.slots.last_mut() {
            Some(last) if last.0.0 / SLOT_MS == slot => *last = (place.at, place.seq),
            _ => self.history.slots.push((place.at, place.seq)),
        }
    }

    fn show(&mut self, place: Place) {
        match self.history.shown.last_mut() {
            Some(stretch) if place.at.since(stretch.last.at) < JOIN_MS => stretch.last = place,
            _ => self.history.shown.push(Stretch {
                first: place,
                last: place,
            }),
        }
    }
}

/// Thins the older half of a list that has grown too long: what stood shorter
/// than a slice of the time it covers goes, and the last of each slice stays, so
/// that the state at every later moment is still the right one.
fn thin<T>(list: &mut Vec<T>, at: impl Fn(&T) -> Moment) {
    if list.len() < MAX_CHANGES {
        return;
    }
    let half = list.len() / 2;
    let (Some(first), Some(last)) = (list.first(), list.get(half)) else {
        return;
    };
    let slice = at(last).since(at(first)) / (MAX_CHANGES as u64 / 8) + 1;
    let slices: Vec<u64> = list[..=half].iter().map(|one| at(one).0 / slice).collect();
    let mut index = 0;
    list.retain(|_| {
        let keep = slices
            .get(index + 1)
            .is_none_or(|next| slices[index] != *next);
        index += 1;
        keep
    });
}

fn short(text: &str) -> String {
    words::clip(text, MAX_WORDS).to_owned()
}

fn short_status(status: &Status) -> Status {
    Status {
        app: short(&status.app),
        state: short(&status.state),
        kind: status.kind.as_deref().map(short),
        msg: short(&status.msg),
        progress: status.progress,
        title: short(&status.title),
    }
}

fn short_program(program: &Foreground) -> Foreground {
    Foreground {
        name: short(&program.name),
        argv: program
            .argv
            .iter()
            .take(MAX_ARGUMENTS)
            .map(|word| short(word))
            .collect(),
        cwd: short(&program.cwd),
    }
}

impl History {
    pub fn uid(&self) -> TerminalUid {
        self.known.uid
    }

    /// The columns of the terminal at `at`.
    pub fn width_at(&self, at: Moment) -> u16 {
        let after = self.widths.partition_point(|(place, _)| place.at <= at);
        match after.checked_sub(1).and_then(|at| self.widths.get(at)) {
            Some((_, cols)) => *cols,
            None => self.known.record.cols,
        }
    }

    /// Where the status that holds at `at` was reported.
    pub fn reported_before(&self, at: Moment) -> Option<Place> {
        let after = self.changes.partition_point(|change| change.place.at <= at);
        after
            .checked_sub(1)
            .and_then(|at| self.changes.get(at))
            .map(|change| change.place)
            .or(self.standing.last)
    }

    /// The last entry at `at` or shortly before it.
    pub fn place_at(&self, at: Moment) -> Option<Place> {
        let after = self.slots.partition_point(|slot| slot.0 <= at);
        let (at, seq) = *self.slots.get(after.checked_sub(1)?)?;
        Some(Place {
            uid: self.uid(),
            at,
            seq,
        })
    }

    /// The place at which the program had drawn what it reported at `place`:
    /// soon after it, and not after `before`.
    pub fn settled(&self, place: Place, before: Option<Moment>) -> Place {
        let mut limit = place.at.plus(SETTLE_MS);
        if let Some(before) = before {
            limit = limit.min(Moment(before.0.saturating_sub(1)));
        }
        self.place_at(limit)
            .filter(|settled| settled.seq > place.seq)
            .unwrap_or(place)
    }

    /// The first entry of the night, or the last one before it.
    pub fn first(&self) -> Place {
        self.slots.first().map_or_else(
            || self.last(),
            |(at, seq)| Place {
                uid: self.uid(),
                at: *at,
                seq: *seq,
            },
        )
    }

    /// The last entry of the night, or the last one before it.
    pub fn last(&self) -> Place {
        self.place_at(Moment(u64::MAX))
            .or(self.standing.last)
            .unwrap_or(Place {
                uid: self.uid(),
                at: self.from,
                seq: 0,
            })
    }

    /// The last moment something was drawn, at or before `at`.
    pub fn shown_before(&self, at: Moment) -> Option<Place> {
        let after = self.shown.partition_point(|stretch| stretch.first.at <= at);
        let stretch = self.shown.get(after.checked_sub(1)?)?;
        if stretch.last.at <= at {
            Some(stretch.last)
        } else {
            self.place_at(at)
        }
    }

    /// The title of the terminal at `at`.
    pub fn title_at(&self, at: Moment) -> &str {
        let after = self.titles.partition_point(|(place, _)| place.at <= at);
        match after.checked_sub(1).and_then(|at| self.titles.get(at)) {
            Some((_, title)) => title,
            None => &self.standing.title,
        }
    }
}

/// Tells whether output draws anything a person can see, across chunks. Reports
/// and cursor moves alone do not count, so a program that only repeats its
/// status is silent.
#[derive(Debug, Default)]
struct Ink {
    state: Escape,
    /// Bytes inside the current string sequence; one that never ends is text.
    inside: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Escape {
    #[default]
    Ground,
    Started,
    Control,
    /// Inside a title, a status report or a picture.
    Text,
    Closing,
}

const LONGEST_STRING: usize = 1 << 20;

impl Ink {
    fn draws(&mut self, bytes: &[u8]) -> bool {
        let mut drawn = false;
        let mut at = 0;
        while let Some(byte) = bytes.get(at) {
            at += 1;
            self.state = match (self.state, byte) {
                (Escape::Ground, 0x1b) => Escape::Started,
                (Escape::Ground, 0x21..=0x7e | 0x80..) if !drawn => {
                    drawn = true;
                    // Only a sequence that this chunk leaves open still
                    // matters, and it begins at the last escape.
                    let Some(last) = bytes[at..].iter().rposition(|byte| *byte == 0x1b) else {
                        return true;
                    };
                    at += last;
                    Escape::Ground
                }
                (Escape::Ground, _) => Escape::Ground,
                (Escape::Started, b'[') => Escape::Control,
                (Escape::Started, b']' | b'P' | b'_' | b'^' | b'X') => {
                    self.inside = 0;
                    Escape::Text
                }
                (Escape::Started, 0x20..=0x2f) => Escape::Started,
                (Escape::Started, _) => Escape::Ground,
                (Escape::Control, 0x40..=0x7e) => Escape::Ground,
                (Escape::Control, 0x1b) => Escape::Started,
                (Escape::Control, _) => Escape::Control,
                (Escape::Text, 0x07 | 0x18 | 0x1a) => Escape::Ground,
                (Escape::Text, 0x1b) => Escape::Closing,
                (Escape::Text, _) if self.inside > LONGEST_STRING => Escape::Ground,
                (Escape::Text, _) => {
                    self.inside += 1;
                    Escape::Text
                }
                (Escape::Closing, b'\\') => Escape::Ground,
                (Escape::Closing, _) => Escape::Started,
            };
        }
        drawn
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
