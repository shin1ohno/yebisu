//! When a terminal was busy, from one look at each segment.

use super::{
    Damage, DamageKind,
    facts::{Fact, is_fact},
    is_visible,
};
use crate::{
    model::{Event, Gap, Moment},
    segment::{Head, Segment},
};

/// Changes closer together than this are one stretch of activity.
const QUIET_MS: u64 = 1000;
/// Points and quiet stretches kept for one segment, which lasts 10 minutes. A
/// segment that claims to last longer gets coarser ones.
const MAX_POINTS: u64 = 4096;

/// A stretch of recorded time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stretch {
    pub from: Moment,
    pub to: Moment,
}

impl Stretch {
    pub fn ms(self) -> u64 {
        self.to.since(self.from)
    }
}

/// How a part of a recording is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub enum Known {
    /// Every entry was counted.
    #[default]
    Counted,
    /// From the distance of the keyframes; the segment was not read yet.
    Estimated,
    /// The recorder reported a possible loss in it.
    Gap,
    /// Entries of it are missing or do not read.
    Damaged,
}

/// One part of the time line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Activity {
    /// Bytes the terminal sent.
    pub bytes: u64,
    /// Separate changes of the screen; 0 while estimated.
    pub changes: u32,
    /// The worst that is known about any moment of it.
    pub known: Known,
}

#[derive(Debug, Clone, Copy, Default)]
struct Point {
    bytes: u32,
    changes: u32,
}

/// What one look at a segment tells.
#[derive(Debug, Default)]
pub(super) struct Survey {
    /// Whether every entry read.
    whole: bool,
    start: Moment,
    /// Milliseconds that one point covers.
    step: u64,
    points: Vec<Point>,
    first: Option<Moment>,
    last: Option<Moment>,
    quiet: Vec<Stretch>,
    pub gaps: Vec<Gap>,
    pub facts: Vec<Fact>,
}

impl Survey {
    /// The damage is entries whose frame is right and whose content is not.
    pub fn of(segment: &Segment) -> (Self, Option<Damage>) {
        let head = segment.head();
        let lasts = head.last.at.since(head.first.at);
        let step = QUIET_MS.max(lasts / MAX_POINTS + 1);
        let mut survey = Self {
            start: head.first.at,
            step,
            points: vec![Point::default(); (lasts / step + 1) as usize],
            ..Self::default()
        };
        let mut read = head.first;
        for entry in segment.entries() {
            let Ok(entry) = entry else {
                let damage = Damage {
                    kind: DamageKind::Unreadable,
                    from: read.at,
                    to: head.last.at,
                    seqs: read.seq..head.last.seq,
                };
                return (survey, Some(damage));
            };
            (read.at, read.seq) = (entry.at, entry.seq + 1);
            if is_visible(&entry) {
                let bytes = match &entry.event {
                    Some(Event::Output(bytes) | Event::Paint { bytes, .. }) => bytes.len(),
                    _ => 0,
                };
                survey.change(entry.at, bytes);
            } else if let Some(event) = entry.event.filter(is_fact) {
                if let Event::Gap(gap) = &event {
                    survey.gaps.push(*gap);
                }
                survey.facts.push(Fact {
                    at: entry.at,
                    seq: entry.seq,
                    event,
                });
            }
        }
        survey.whole = true;
        (survey, None)
    }

    fn change(&mut self, at: Moment, bytes: usize) {
        let point = (at.since(self.start) / self.step) as usize;
        if let Some(point) = self.points.get_mut(point) {
            point.bytes = point
                .bytes
                .saturating_add(u32::try_from(bytes).unwrap_or(u32::MAX));
            point.changes += 1;
        }
        let since = *self.last.get_or_insert(at);
        self.first.get_or_insert(at);
        if at.since(since) >= self.step && (self.quiet.len() as u64) < MAX_POINTS {
            self.quiet.push(Stretch {
                from: since,
                to: at,
            });
        }
        self.last = Some(at);
    }

    pub fn first_change(&self) -> Option<Moment> {
        self.first
    }
}

pub(super) fn activity(
    span: Stretch,
    buckets: usize,
    heads: &[Head],
    surveys: &[Option<Survey>],
    damages: &[Damage],
) -> Vec<Activity> {
    let mut line = Line {
        span,
        parts: vec![Activity::default(); buckets],
    };
    if buckets == 0 {
        return line.parts;
    }
    for (head, survey) in heads.iter().zip(surveys) {
        match survey {
            Some(survey) => {
                for (at, point) in (0_u64..).zip(&survey.points) {
                    let from = survey.start.plus(at * survey.step);
                    if let Some(part) = line.at(from) {
                        part.bytes += u64::from(point.bytes);
                        part.changes = part.changes.saturating_add(point.changes);
                    }
                }
                for gap in &survey.gaps {
                    line.mark(gap.from, gap.to, Known::Gap);
                }
            }
            None => line.estimate(head),
        }
    }
    for damage in damages {
        line.mark(damage.from, damage.to, Known::Damaged);
    }
    line.parts
}

struct Line {
    span: Stretch,
    parts: Vec<Activity>,
}

impl Line {
    fn index(&self, at: Moment) -> usize {
        let total = u128::from(self.span.ms()) + 1;
        let index = u128::from(at.since(self.span.from)) * self.parts.len() as u128 / total;
        usize::try_from(index).unwrap_or(usize::MAX)
    }

    fn at(&mut self, at: Moment) -> Option<&mut Activity> {
        let index = self.index(at);
        self.parts.get_mut(index)
    }

    fn mark(&mut self, from: Moment, to: Moment, known: Known) {
        let (first, last) = (self.index(from), self.index(to));
        for part in self
            .parts
            .iter_mut()
            .take(last.saturating_add(1))
            .skip(first)
        {
            part.known = part.known.max(known);
        }
    }

    /// Spreads a segment's bytes evenly between its keyframes, which follow
    /// each other at equal amounts of output.
    fn estimate(&mut self, head: &Head) {
        self.mark(head.first.at, head.last.at, Known::Estimated);
        let keys = head.keys.len().max(1) as u64;
        let ends = head.keys.iter().skip(1).map(|key| key.at);
        let mut from = head.keys.first().map_or(head.first.at, |key| key.at);
        for to in ends.chain([head.last.at]) {
            let (first, last) = (self.index(from), self.index(to));
            let count = (last.saturating_sub(first) + 1) as u64;
            for part in self
                .parts
                .iter_mut()
                .take(last.saturating_add(1))
                .skip(first)
            {
                part.bytes += head.raw_bytes / keys / count;
            }
            from = to;
        }
    }
}

pub(super) fn idle(
    span: Stretch,
    ms: u64,
    heads: &[Head],
    surveys: &[Option<Survey>],
) -> Vec<Stretch> {
    let mut found = Vec::new();
    let mut note = |from: Moment, to: Moment| {
        if to.since(from) >= ms.max(1) {
            found.push(Stretch { from, to });
        }
    };
    // Nothing changed since then, as far as anybody can tell.
    let mut since = span.from;
    let mut end = heads.first().map(|head| head.first);
    for (head, survey) in heads.iter().zip(surveys) {
        if let Some(end) = end.filter(|end| end.seq != head.first.seq) {
            // Nobody knows what happened in the hole.
            note(since, end.at);
            since = head.first.at;
        }
        end = Some(head.last);
        match survey {
            Some(survey) if survey.whole => {
                if let (Some(first), Some(last)) = (survey.first, survey.last) {
                    note(since, first);
                    survey
                        .quiet
                        .iter()
                        .for_each(|quiet| note(quiet.from, quiet.to));
                    since = last;
                }
            }
            // Not read, and the terminal sent nothing in it.
            None if head.raw_bytes == 0 => {}
            _ => {
                note(since, head.first.at);
                since = head.last.at;
            }
        }
    }
    note(since, span.to);
    found
}
