//! Any moment of a recording, and forwards from there.
//!
//! [`Player`] asks a [`Source`] for one segment at a time, starts at the
//! nearest keyframe before a moment and plays the entries after it. Time is
//! recorded time only: the caller says how far to go, so any speed, a pause
//! and a jump over idle stretches need nothing here.
//!
//! What is not there is said: a segment that is missing or does not read is
//! [`Damage`], and the screen keeps what was on it before. A moment shows the
//! same whether the player went there or jumped.
//!
//! Its memory is that of one segment and of a few thousand numbers for each
//! that was looked at, whatever a file says. Its time is not bounded: a file
//! made to be slow keeps it busy, so it runs on a worker.

mod facts;
mod reel;
mod sight;
mod source;
mod survey;

pub use facts::{Ended, Facts};
pub use source::{Loaded, Source};
pub use survey::{Activity, Known, Stretch};

use crate::{
    Error, Result,
    event_code::Decoded,
    model::{Event, Gap, Moment, PaintReason, Place},
    screen::{Screen, TimedScreen},
    segment::Segment,
};
use reel::{Reel, Until, end_of, stretch};
use sight::Sight;
use std::{ops::Range, sync::Arc};
use survey::{Before, Survey};

/// Why a stretch cannot be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DamageKind {
    /// No segment holds these entries.
    Missing,
    /// The segment is there and does not read.
    Unreadable,
}

/// Entries that existed and cannot be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damage {
    pub kind: DamageKind,
    pub from: Moment,
    pub to: Moment,
    /// The numbers of the entries.
    pub seqs: Range<u64>,
}

/// What moving forwards came across.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Played {
    /// The screen may look different now.
    pub changed: bool,
    /// Something else happened: a title, a status, a gap, damage.
    pub noted: bool,
}

/// Plays one terminal's recording.
pub struct Player<S: Source> {
    source: S,
    screen: TimedScreen,
    facts: Facts,
    reel: Reel,
    now: Moment,
    /// The number of the next entry.
    seq: u64,
    /// When the last entry was that is applied.
    applied: Moment,
    /// The screen is not what the next entry was written on: only a keyframe
    /// goes on from here.
    broken: bool,
    damages: Vec<Damage>,
    /// Those of all surveys, in the order of their start.
    gaps: Vec<Gap>,
    surveys: Vec<Option<Survey>>,
    /// The segment that was looked at last, and what it said before each of
    /// its keyframes.
    told: (usize, Vec<Before>),
}

impl<S: Source> Player<S> {
    /// Stands at the beginning. Fails when the source has no segment, or
    /// segments of several terminals or out of order.
    pub fn new(source: S) -> Result<Self> {
        let heads = source.heads();
        let first = heads.first().ok_or(Error::Invalid("empty recording"))?;
        let ordered = heads.windows(2).all(|pair| {
            pair[0].uid == pair[1].uid
                && pair[0].last.seq <= pair[1].first.seq
                && pair[0].last.at <= pair[1].first.at
        });
        if !ordered {
            return Err(Error::Invalid("order of segments"));
        }
        let start = first.first;
        let mut player = Self {
            damages: source::missing(heads),
            gaps: Vec::new(),
            surveys: heads.iter().map(|_| None).collect(),
            told: (0, Vec::new()),
            source,
            screen: blank(None),
            facts: Facts::default(),
            reel: Reel::new(0, None, 0),
            now: start.at,
            seq: start.seq,
            applied: start.at,
            broken: true,
        };
        player.seek(start.at);
        Ok(player)
    }

    pub fn source(&self) -> &S {
        &self.source
    }

    pub fn source_mut(&mut self) -> &mut S {
        &mut self.source
    }

    /// The first and the last moment of the recording.
    pub fn span(&self) -> Stretch {
        let heads = self.source.heads();
        let from = heads.first().map_or(self.now, |head| head.first.at);
        let to = heads.last().map_or(self.now, |head| head.last.at);
        Stretch { from, to }
    }

    pub fn now(&self) -> Moment {
        self.now
    }

    /// Where the player stands: after the entry with this number. `None`
    /// before the first one.
    pub fn place(&self) -> Option<Place> {
        let head = self.source.heads().first()?;
        Some(Place {
            uid: head.uid,
            at: self.now,
            seq: self.seq.checked_sub(1)?,
        })
    }

    /// The screen at [`now`](Self::now); inside [`damage`](Self::damage), the
    /// last one before it.
    pub fn screen(&self) -> &Screen {
        self.screen.screen()
    }

    /// Title, status and the like, as far as the segments played since the
    /// last jump have told them.
    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// Damage that covers this moment.
    pub fn damage(&self) -> Option<&Damage> {
        self.damages
            .iter()
            .find(|damage| damage.from <= self.now && self.now < damage.to)
            // A segment that does not read can be shorter than a millisecond.
            .or_else(|| {
                let unread = |damage: &&Damage| damage.seqs.contains(&self.seq);
                self.broken
                    .then(|| self.damages.iter().find(unread))
                    .flatten()
            })
    }

    /// All damage known so far, in order. Missing segments are known from the
    /// start, unreadable ones once they were asked for.
    pub fn damages(&self) -> &[Damage] {
        &self.damages
    }

    /// Shows the screen as it was at `at`, after everything of that
    /// millisecond. A moment outside the recording becomes its nearest end.
    pub fn seek(&mut self, at: Moment) {
        let span = self.span();
        let at = at.clamp(span.from, span.to);
        let heads = self.source.heads();
        let index = heads
            .partition_point(|head| head.first.at <= at)
            .saturating_sub(1);
        // Between the last entry of a segment and the first keyframe of the
        // next, an update may still have been waiting: the older one knows.
        let early = heads[index].keys.first().is_some_and(|key| at < key.at);
        let before = index
            .checked_sub(1)
            .filter(|before| early && heads[*before].last.seq == heads[index].first.seq);
        let key = |segment: &Segment| segment.key_before(at);
        let shown = before.into_iter().chain([index]).any(|index| {
            let near = self.reel.index == index && !self.broken && self.now <= at;
            let same = near && self.reel.segment.as_deref().map(key) == Some(self.reel.key);
            same || self.start(index, key)
        });
        if !shown {
            self.stand_in(index);
        }
        self.advance(at);
    }

    /// Shows the screen right after the entry `place.seq`, although others of
    /// the same millisecond may follow. An update that is pending there stays
    /// so. Returns whether that entry is there and was applied; if not, this
    /// is [`seek`](Self::seek) to its moment.
    pub fn seek_place(&mut self, place: Place) -> bool {
        let heads = self.source.heads();
        let index = heads.partition_point(|head| head.last.seq <= place.seq);
        let inside = heads
            .get(index)
            .is_some_and(|head| head.uid == place.uid && head.first.seq <= place.seq);
        let key = |segment: &Segment| {
            let keys = &segment.head().keys;
            keys.partition_point(|key| key.seq <= place.seq)
                .saturating_sub(1)
        };
        if inside && self.start(index, key) {
            self.run(Until::Entry(place.seq));
            if self.seq > place.seq && !self.broken {
                self.now = self.applied;
                return true;
            }
        }
        self.seek(place.at);
        false
    }

    /// Plays everything up to `to`. Never goes back.
    pub fn advance(&mut self, to: Moment) -> Played {
        let (from, to) = (self.now, to.min(self.span().to));
        let mut played = self.run(Until::Moment(to));
        played.changed |= self.screen.pass(to);
        played.noted |= self.damages.iter().any(|damage| {
            (from < damage.from && damage.from <= to) || (from < damage.to && damage.to <= to)
        });
        self.now = self.now.max(to);
        played
    }

    /// When the screen changes next, or damage or a gap begins or ends: where
    /// a viewer goes to skip idle time. `None` when nothing follows.
    pub fn next_change(&mut self) -> Option<Moment> {
        // First, for this may find damage and gaps.
        let later = self.next_visible();
        let damages = self.damages.iter().flat_map(|d| [d.from, d.to]);
        let gaps = self.gaps.iter().flat_map(|gap| [gap.from, gap.to]);
        let edge = damages.chain(gaps).filter(|edge| *edge > self.now).min();
        let end = self.span().to;
        let stops = [self.screen.due(), later, edge].into_iter().flatten();
        // Nobody gets to what is after the end.
        stops.min().filter(|stop| *stop <= end)
    }

    /// The next entry a viewer sees, without applying anything.
    fn next_visible(&mut self) -> Option<Moment> {
        let mut size = (self.screen().cols(), self.screen().rows());
        let mut sight = Sight::at_size(size.0, size.1);
        let mut next = self.seq;
        let mut entries = self.reel.ahead.iter();
        let mut changes = |at: Moment, seq: u64, event: Option<&Event>| {
            // After entries that do not read, a keyframe is a change as well.
            let skipped = seq != next;
            next = seq + 1;
            let changed = event.is_some_and(|event| sight.changes(event));
            (skipped || changed).then_some(at)
        };
        let found = entries
            .find_map(|entry| changes(entry.at, entry.seq, entry.event.as_ref()))
            .or_else(|| {
                let mut entries = self.reel.beyond(self.seq);
                entries.find_map(|entry| changes(entry.at, entry.seq, entry.event.as_ref()))
            });
        if found.is_some() {
            return found;
        }
        size = sight.size().unwrap_or(size);
        for index in self.reel.index + 1..self.surveys.len() {
            if self.surveys[index].is_none() {
                self.load(index);
            }
            let survey = self.surveys[index].as_ref();
            if let Some(at) = survey.and_then(|survey| survey.first_change(&mut size)) {
                return Some(at);
            }
        }
        None
    }

    /// Shows a keyframe of segment `index`; its entries follow. `false` if the
    /// segment does not read, and then nothing else happened.
    fn start(&mut self, index: usize, key: impl Fn(&Segment) -> usize) -> bool {
        let Some(segment) = self.load(index) else {
            return false;
        };
        let head = segment.head();
        let key = key(&segment);
        let Some(point) = head.keys.get(key) else {
            return false;
        };
        // The first keyframe has in front of it what the segment says about
        // the terminal; for the others, somebody has to look.
        if key > 0 && self.told.0 != index {
            self.told = (index, Survey::of(&segment).before);
        }
        let before = self.told.1.get(key).filter(|_| key > 0);
        let before = before.cloned().unwrap_or_default();
        self.screen = blank(before.size);
        self.facts = before.facts;
        self.broken = true;
        (self.now, self.seq) = match key {
            0 => (head.first.at, head.first.seq),
            _ => (point.at, point.seq),
        };
        self.reel = Reel::new(index, Some(Arc::clone(&segment)), key);
        self.run(Until::Entry(point.seq));
        true
    }

    /// For a segment that does not read: the last screen before it, as for
    /// somebody who comes from there, or a blank one.
    fn stand_in(&mut self, index: usize) {
        let last_key = |segment: &Segment| segment.head().keys.len().saturating_sub(1);
        let before = (0..index)
            .rev()
            .find(|before| self.start(*before, last_key));
        if let Some(before) = before {
            let last = self.source.heads()[before].last;
            self.run(Until::Entry(last.seq.saturating_sub(1)));
            self.screen.pass(last.at);
        } else {
            self.screen = blank(None);
            self.facts = Facts::default();
        }
        let first = self.source.heads()[index].first;
        (self.now, self.seq, self.broken) = (first.at, first.seq, true);
        self.reel = Reel::new(index, None, 0);
    }

    /// Unpacks a segment, and looks through it the first time. `None` is
    /// damage, and noted.
    fn load(&mut self, index: usize) -> Option<Arc<Segment>> {
        if let Some(segment) = &self.reel.segment
            && self.reel.index == index
        {
            return Some(Arc::clone(segment));
        }
        let segment = self.source.segment(index).ok();
        let head = &self.source.heads()[index];
        // Not one that a source mixed up.
        let segment = segment.filter(|segment| segment.head() == head);
        let before = self.surveys[index].as_ref().map(|survey| survey.reads);
        if before == Some(segment.is_some()) {
            return segment;
        }
        // It is new, or a network came back, or went away.
        let seqs = head.first.seq..head.last.seq;
        self.damages.retain(|damage| {
            damage.kind != DamageKind::Unreadable || !seqs.contains(&damage.seqs.start)
        });
        if let Some(segment) = &segment {
            let look = Survey::of(segment);
            self.surveys[index] = Some(look.survey);
            self.told = (index, look.before);
            self.damages.extend(look.damages);
            let gaps = self.surveys.iter().flatten().flat_map(|s| &s.gaps);
            self.gaps = gaps.copied().collect();
            self.gaps.sort_by_key(|gap| gap.from);
        } else {
            // What it told before stays true.
            self.surveys[index].get_or_insert_default().reads = false;
            self.damages.push(Damage {
                kind: DamageKind::Unreadable,
                from: head.first.at,
                to: head.last.at,
                seqs,
            });
        }
        self.damages.sort_by_key(|damage| damage.seqs.start);
        segment
    }

    /// Plays entries up to `until`, over keyframes and into later segments.
    fn run(&mut self, until: Until) -> Played {
        let mut played = Played::default();
        let covered = |entry: &Decoded| until.covers(entry.at, entry.seq);
        loop {
            while self.reel.ahead.front().is_some_and(covered)
                && let Some(entry) = self.reel.ahead.pop_front()
            {
                self.play(entry, &mut played);
            }
            if !self.reel.ahead.is_empty() {
                return played;
            }
            if let Some(segment) = self.reel.segment.clone().filter(|_| self.reel.more) {
                let mut rest = stretch(&segment, self.reel.key, self.seq).peekable();
                // Straight from the segment: to stop and find the place again
                // for every few entries would take the square of their number.
                while let Some(entry) = rest.next_if(covered) {
                    self.play(entry, &mut played);
                }
                self.reel.read_ahead(&mut rest);
            } else if !self.turn(until, &mut played) {
                return played;
            }
        }
    }

    /// Goes on to the next keyframe or segment, unless it is after `until`.
    fn turn(&mut self, until: Until, played: &mut Played) -> bool {
        if matches!(until, Until::Entry(last) if last < self.seq) {
            // Whether the next entry reads is not asked.
            return false;
        }
        if let Some(segment) = &self.reel.segment {
            // What is left of the stretch does not read.
            self.broken |= self.seq != end_of(segment, self.reel.key);
            if let Some(key) = segment.head().keys.get(self.reel.key + 1) {
                let on = until.covers(key.at, key.seq);
                if on {
                    self.reel.turn();
                }
                return on;
            }
        }
        let index = self.reel.index + 1;
        let Some(head) = self.source.heads().get(index) else {
            return false;
        };
        let (first, key) = (head.first, head.keys.first().map(|key| key.seq));
        if !until.covers(first.at, first.seq) {
            return false;
        }
        let segment = self.load(index);
        self.broken |= segment.is_none() || first.seq != self.seq;
        self.seq = first.seq;
        self.now = self.now.max(first.at);
        self.reel = Reel::new(index, segment, 0);
        if self.broken
            && self.reel.segment.is_some()
            && let Some(key) = key
        {
            // Also if the keyframe is later than `until`: the segment began
            // with this screen, and then nothing happened for a while.
            let shown = self.run(Until::Entry(key));
            played.changed |= shown.changed;
            played.noted |= shown.noted;
        }
        true
    }

    /// Applies one entry.
    fn play(&mut self, entry: Decoded, played: &mut Played) {
        // Entries that did not read: this one is a keyframe.
        self.broken |= entry.seq != self.seq;
        self.seq = entry.seq + 1;
        self.applied = entry.at;
        played.changed |= self.screen.pass(entry.at);
        let Some(event) = entry.event else {
            return;
        };
        if let Event::Paint { reason, .. } = &event {
            if *reason == PaintReason::Keyframe && !self.broken {
                // The screen has this state already.
                return;
            }
            self.broken = false;
        }
        played.changed |= self.screen.apply(entry.at, &event);
        played.noted |= self.facts.note(entry.at, event);
    }

    /// Reads one more segment for [`activity`](Self::activity),
    /// [`idle`](Self::idle) and [`gaps`](Self::gaps), and returns whether there
    /// are others left. A viewer shows a first scrubber at once and calls this
    /// while it is idle.
    pub fn survey_next(&mut self) -> bool {
        let mut left = (0..self.surveys.len()).filter(|index| self.surveys[*index].is_none());
        let (next, more) = (left.next(), left.next().is_some());
        if let Some(index) = next {
            self.load(index);
        }
        more
    }

    /// How busy the terminal was, in equal parts of [`span`](Self::span).
    /// Segments not read yet are estimated from their heads.
    pub fn activity(&self, buckets: usize) -> Vec<Activity> {
        survey::activity(
            self.span(),
            buckets,
            self.source.heads(),
            &self.surveys,
            &self.damages,
        )
    }

    /// Stretches of at least `ms`, and of at least a second, in which nothing
    /// changes and nothing is missing, as far as segments have been read.
    pub fn idle(&self, ms: u64) -> Vec<Stretch> {
        survey::idle(
            self.span(),
            ms,
            self.source.heads(),
            &self.surveys,
            &self.gaps,
        )
    }

    /// The gaps that the recorder reported, as far as segments have been read:
    /// see [`gaps_known`](Self::gaps_known).
    pub fn gaps(&self) -> impl Iterator<Item = &Gap> {
        self.gaps.iter()
    }

    /// The gap that covers this moment. `None` means that there is none only
    /// if [`gaps_known`](Self::gaps_known); else it must not be shown as that.
    pub fn gap(&self) -> Option<&Gap> {
        self.gaps
            .iter()
            .find(|gap| gap.from <= self.now && self.now < gap.to)
    }

    /// Whether every gap at this moment is known. A gap is written down when
    /// it is over, and some only when the terminal ends, so all later segments
    /// must have been read: [`survey_next`](Self::survey_next) does that.
    pub fn gaps_known(&self) -> bool {
        survey::gaps_known_from(self.source.heads(), &self.surveys)
            .is_some_and(|from| from <= self.now)
    }
}

/// A blank screen, of a usual size if nobody knows which.
fn blank(size: Option<(u16, u16)>) -> TimedScreen {
    let (cols, rows) = size.unwrap_or((80, 24));
    TimedScreen::new(cols, rows)
}

#[cfg(all(test, feature = "write"))]
#[path = "replay_tests.rs"]
mod tests;
