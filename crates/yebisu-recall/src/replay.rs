//! Any moment of a recording, and forwards from there.
//!
//! [`Player`] asks a [`Source`] for one segment at a time, starts at the
//! nearest keyframe before a moment and plays the entries after it. Time is
//! recorded time only: the caller says how far to go, so any speed, a pause
//! and a jump over idle stretches need nothing here.
//!
//! What is not there is said: a segment that is missing or does not read is
//! [`Damage`], and the screen keeps what was on it before.

mod facts;
mod survey;

pub use facts::{Ended, Facts};
pub use survey::{Activity, Known, Stretch};

use crate::{
    Error, Result,
    event_code::{Cursor, Decoded},
    model::{Event, Gap, Moment, PaintReason, Place},
    screen::{Screen, TimedScreen},
    segment::{Head, Segment},
};
use std::{collections::VecDeque, ops::Range, sync::Arc};
use survey::Survey;

/// Where the segments of one terminal come from: a disk, the network, memory.
pub trait Source {
    /// The heads of the segments that exist, in the order of their numbers.
    fn heads(&self) -> &[Head];

    /// Segment `index` of [`heads`](Self::heads), unpacked. The player asks
    /// for the same one again after it has been elsewhere.
    fn segment(&mut self, index: usize) -> Result<Arc<Segment>>;
}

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

/// The segment being played.
struct Reel {
    index: usize,
    /// `None` for one that does not read.
    segment: Option<Arc<Segment>>,
    /// The keyframe that `queue` started from.
    key: usize,
    /// Entries up to the next keyframe that are not applied yet.
    queue: VecDeque<Decoded>,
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
    /// The screen is not what the next entry was written on: only a keyframe
    /// goes on from here.
    broken: bool,
    damages: Vec<Damage>,
    surveys: Vec<Option<Survey>>,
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
            damages: missing(heads),
            surveys: heads.iter().map(|_| None).collect(),
            source,
            screen: TimedScreen::new(80, 24),
            facts: Facts::default(),
            reel: Reel {
                index: 0,
                segment: None,
                key: 0,
                queue: VecDeque::new(),
            },
            now: start.at,
            seq: start.seq,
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

    /// Title, status and the like, as far as the segment being played has
    /// told them.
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
        for index in before.into_iter().chain([index]) {
            let near = self.reel.index == index && !self.broken && self.now <= at;
            let key = |segment: &Segment| segment.key_before(at);
            if !near || self.reel.segment.as_deref().map(key) != Some(self.reel.key) {
                self.start(index, key);
            }
            if self.reel.segment.is_some() {
                break;
            }
        }
        self.advance(at);
    }

    /// Shows the screen right after the entry `place.seq`, although others of
    /// the same millisecond may follow. An update that is pending there stays
    /// so. Returns whether that entry is there.
    pub fn seek_place(&mut self, place: Place) -> bool {
        let heads = self.source.heads();
        let index = heads.partition_point(|head| head.last.seq <= place.seq);
        let inside = heads
            .get(index)
            .is_some_and(|head| head.uid == place.uid && head.first.seq <= place.seq);
        if !inside {
            self.seek(place.at);
            return false;
        }
        self.start(index, |segment| {
            let keys = &segment.head().keys;
            keys.partition_point(|key| key.seq <= place.seq)
                .saturating_sub(1)
        });
        while self.seq <= place.seq {
            let Some(entry) = self.next_entry(None) else {
                return false;
            };
            self.now = entry.at;
            self.play(entry);
        }
        true
    }

    /// Plays everything up to `to`. Never goes back.
    pub fn advance(&mut self, to: Moment) -> Played {
        let (from, to) = (self.now, to.min(self.span().to));
        let mut played = Played::default();
        while let Some(entry) = self.next_entry(Some(to)) {
            self.now = self.now.max(entry.at);
            let step = self.play(entry);
            played.changed |= step.changed;
            played.noted |= step.noted;
        }
        played.changed |= self.screen.pass(to);
        played.noted |= self.damages.iter().any(|damage| {
            (from < damage.from && damage.from <= to) || (from < damage.to && damage.to <= to)
        });
        self.now = self.now.max(to);
        played
    }

    /// When the screen changes next, or damage begins: where a viewer goes to
    /// skip idle time. `None` at the end.
    pub fn next_change(&mut self) -> Option<Moment> {
        let update = self.screen.due();
        let later = self.next_visible();
        // A stretch of damage is worth a stop, on the way in and out.
        let now = self.now;
        let edges = self.damages.iter().flat_map(|d| [d.from, d.to]);
        let edge = edges.filter(|edge| *edge > now).min();
        [update, later, edge].into_iter().flatten().min()
    }

    /// The next entry a viewer sees, without applying anything.
    fn next_visible(&mut self) -> Option<Moment> {
        let mut entries = self.reel.queue.iter();
        if let Some(entry) = entries.find(|entry| is_visible(entry)) {
            return Some(entry.at);
        }
        if let Some(segment) = &self.reel.segment {
            for key in self.reel.key + 1..segment.head().keys.len() {
                let found = stretch(segment, key).find(is_visible);
                if let Some(entry) = found {
                    return Some(entry.at);
                }
            }
        }
        for index in self.reel.index + 1..self.surveys.len() {
            // Nothing the terminal sent: nothing to unpack it for.
            if self.source.heads()[index].raw_bytes == 0 {
                continue;
            }
            if self.surveys[index].is_none() {
                self.load(index);
            }
            if let Some(at) = self.surveys[index].as_ref().and_then(Survey::first_change) {
                return Some(at);
            }
        }
        None
    }

    /// Shows a keyframe of segment `index`; its entries follow.
    fn start(&mut self, index: usize, key: impl Fn(&Segment) -> usize) {
        let segment = self.load(index);
        let head = &self.source.heads()[index];
        let first = head.first;
        let key = segment.as_deref().map_or(0, key);
        let from = head.keys.get(key).map_or(first.seq, |point| point.seq);
        self.broken = true;
        self.facts = Facts::default();
        self.now = first.at;
        self.seq = first.seq;
        if segment.is_none() {
            self.show_what_came_before(index);
        } else if key > 0 {
            // What the segment said about the terminal before that keyframe.
            let (size, facts) = self.surveys[index].iter().flat_map(|s| &s.facts).fold(
                (None, Facts::default()),
                |(size, mut facts), fact| match &fact.event {
                    _ if fact.seq >= from => (size, facts),
                    Event::Size { cols, rows } => (Some((*cols, *rows)), facts),
                    event => {
                        facts.note(fact.at, event);
                        (size, facts)
                    }
                },
            );
            self.facts = facts;
            self.seq = from;
            if let Some((cols, rows)) = size {
                self.screen = TimedScreen::new(cols, rows);
            }
        }
        self.reel = Reel {
            index,
            segment,
            key,
            queue: VecDeque::new(),
        };
        self.fill(key);
        // A recording begins before its first keyframe; nothing older is known.
        while self.broken
            && let Some(entry) = self.reel.queue.pop_front()
        {
            self.play(entry);
        }
    }

    /// Reads the entries from one keyframe to the next.
    fn fill(&mut self, key: usize) {
        self.reel.key = key;
        self.reel.queue = match &self.reel.segment {
            Some(segment) => stretch(segment, key).collect(),
            None => VecDeque::new(),
        };
    }

    /// For a segment that does not read: the last screen of the one before,
    /// or a blank one.
    fn show_what_came_before(&mut self, index: usize) {
        let size = (self.screen().cols(), self.screen().rows());
        self.screen = TimedScreen::new(size.0, size.1);
        let Some(segment) = index.checked_sub(1).and_then(|index| self.load(index)) else {
            return;
        };
        let head = segment.head();
        let last = head.keys.len().saturating_sub(1);
        let from = head.keys.get(last).map_or(0, |key| key.seq);
        let sizes = self.surveys[index - 1].iter().flat_map(|s| &s.facts);
        let sizes = sizes.filter(|fact| fact.seq < from);
        for fact in sizes.filter(|fact| matches!(fact.event, Event::Size { .. })) {
            self.screen.apply(fact.at, &fact.event);
        }
        for entry in stretch(&segment, last) {
            if let Some(event) = &entry.event {
                self.screen.apply(entry.at, event);
            }
        }
        self.screen.pass(head.last.at);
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
        let whole = Damage {
            kind: DamageKind::Unreadable,
            from: head.first.at,
            to: head.last.at,
            seqs: head.first.seq..head.last.seq,
        };
        let known = self.damages.iter().position(|damage| *damage == whole);
        let damage = match (&segment, known) {
            // It reads now: a network came back.
            (Some(segment), Some(at)) => {
                self.damages.remove(at);
                self.survey(index, segment)
            }
            (Some(segment), None) if self.surveys[index].is_none() => self.survey(index, segment),
            (None, None) => {
                self.surveys[index] = Some(Survey::default());
                Some(whole)
            }
            _ => None,
        };
        if let Some(damage) = damage {
            self.damages.push(damage);
            self.damages.sort_by_key(|damage| damage.seqs.start);
        }
        segment
    }

    fn survey(&mut self, index: usize, segment: &Segment) -> Option<Damage> {
        let (survey, damage) = Survey::of(segment);
        self.surveys[index] = Some(survey);
        damage
    }

    /// The next entry, from the next keyframe or segment if need be, unless
    /// it is after `limit`.
    fn next_entry(&mut self, limit: Option<Moment>) -> Option<Decoded> {
        loop {
            if let Some(entry) = self.reel.queue.front() {
                if limit.is_some_and(|limit| entry.at > limit) {
                    return None;
                }
                return self.reel.queue.pop_front();
            }
            let keys = match &self.reel.segment {
                Some(segment) => segment.head().keys.len(),
                None => 0,
            };
            if self.reel.key + 1 < keys {
                self.fill(self.reel.key + 1);
                continue;
            }
            let index = self.reel.index + 1;
            let head = self.source.heads().get(index)?;
            if limit.is_some_and(|limit| head.first.at > limit) {
                return None;
            }
            if head.first.seq != self.seq {
                self.broken = true;
            }
            let first = head.first;
            let segment = self.load(index);
            self.broken |= segment.is_none();
            self.seq = first.seq;
            self.reel = Reel {
                index,
                segment,
                key: 0,
                queue: VecDeque::new(),
            };
            self.fill(0);
        }
    }

    /// Applies one entry.
    fn play(&mut self, entry: Decoded) -> Played {
        let mut played = Played::default();
        // Entries that did not read: what follows them starts at a keyframe.
        self.broken |= entry.seq != self.seq;
        self.seq = entry.seq + 1;
        played.changed |= self.screen.pass(entry.at);
        let Some(event) = entry.event else {
            return played;
        };
        played.noted |= self.facts.note(entry.at, &event);
        match &event {
            // The screen has this state already.
            Event::Paint {
                reason: PaintReason::Keyframe,
                ..
            } if !self.broken => return played,
            // It would be drawn on the wrong screen.
            Event::Output(_) if self.broken => return played,
            Event::Paint { .. } => self.broken = false,
            _ => {}
        }
        played.changed |= self.screen.apply(entry.at, &event);
        played
    }

    /// Reads one more segment for [`activity`](Self::activity) and
    /// [`idle`](Self::idle), and returns whether there are others left. A
    /// viewer shows a first scrubber at once and calls this while it is idle.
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

    /// Stretches of at least `ms` without any change, as far as segments have
    /// been read.
    pub fn idle(&self, ms: u64) -> Vec<Stretch> {
        survey::idle(self.span(), ms, self.source.heads(), &self.surveys)
    }

    /// The gaps that the recorder reported, as far as segments have been read.
    pub fn gaps(&self) -> impl Iterator<Item = &Gap> {
        self.surveys
            .iter()
            .flatten()
            .flat_map(|survey| &survey.gaps)
    }

    /// The gap that covers this moment.
    pub fn gap(&self) -> Option<&Gap> {
        self.gaps()
            .find(|gap| gap.from <= self.now && self.now < gap.to)
    }
}

/// A recording that is wholly in memory.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    heads: Vec<Head>,
    segments: Vec<Arc<Segment>>,
}

impl Loaded {
    /// Takes the segments in any order.
    pub fn new(segments: impl IntoIterator<Item = Arc<Segment>>) -> Self {
        let mut segments: Vec<_> = segments.into_iter().collect();
        segments.sort_by_key(|segment| segment.head().index);
        let heads = segments.iter().map(|segment| segment.head().clone());
        Self {
            heads: heads.collect(),
            segments,
        }
    }
}

impl Source for Loaded {
    fn heads(&self) -> &[Head] {
        &self.heads
    }

    fn segment(&mut self, index: usize) -> Result<Arc<Segment>> {
        let segment = self.segments.get(index).map(Arc::clone);
        segment.ok_or(Error::Invalid("segment number"))
    }
}

/// Holes between the segments that exist.
fn missing(heads: &[Head]) -> Vec<Damage> {
    let mut damages = Vec::new();
    let mut end = None;
    for head in heads {
        let first = head.first;
        let before = end.unwrap_or(Cursor {
            // Nobody knows since when: older segments may have been deleted.
            at: first.at,
            seq: 0,
        });
        if before.seq != first.seq {
            damages.push(Damage {
                kind: DamageKind::Missing,
                from: before.at,
                to: first.at,
                seqs: before.seq..first.seq,
            });
        }
        end = Some(head.last);
    }
    damages
}

/// Entries of one keyframe up to the next, with the segment's first two
/// before the first. Ends where an entry does not read.
fn stretch(segment: &Segment, key: usize) -> impl Iterator<Item = Decoded> + '_ {
    let entries = match key {
        0 => segment.entries(),
        _ => segment.entries_from(key),
    };
    let end = segment.head().keys.get(key + 1).map(|next| next.seq);
    entries
        .map_while(Result::ok)
        .take_while(move |entry| end.is_none_or(|end| entry.seq < end))
}

/// Whether an entry changes what is on the screen.
fn is_visible(entry: &Decoded) -> bool {
    match &entry.event {
        Some(Event::Output(bytes)) => !bytes.is_empty(),
        Some(Event::Paint { reason, .. }) => *reason != PaintReason::Keyframe,
        _ => false,
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "replay_tests.rs"]
mod tests;
