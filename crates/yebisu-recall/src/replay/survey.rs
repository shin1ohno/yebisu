//! When a terminal was busy, from one look at each segment.

use super::{Damage, DamageKind, Facts, reel::stretch, sight::Sight};
use crate::{
    event_code::Cursor,
    model::{Event, Gap, Moment},
    segment::{Head, Segment},
};

/// Changes closer together than this are one stretch of activity.
const QUIET_MS: u64 = 1000;
/// Points for one segment, which lasts 10 minutes. A segment that claims to
/// last longer gets coarser ones. No more quiet stretches than that fit in it.
const MAX_POINTS: u64 = 4096;
/// Gaps told apart in one segment. If there are more, the last one is made to
/// cover the rest: too much rather than too little.
const MAX_GAPS: usize = 4096;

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
    /// Every entry was counted, and nothing reports a loss.
    #[default]
    Counted,
    /// Every entry was counted. A gap is reported when it is over, or when the
    /// terminal ends, and not all later segments could be read yet.
    Provisional,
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

/// What a segment said before one of its later keyframes.
#[derive(Debug, Clone, Default)]
pub(super) struct Before {
    pub size: Option<(u16, u16)>,
    pub facts: Facts,
}

/// What one look at a segment tells.
#[derive(Debug, Default)]
pub(super) struct Survey {
    /// Whether the segment was there when it was last asked for.
    pub reads: bool,
    /// Whether every entry read.
    pub whole: bool,
    start: Moment,
    /// Milliseconds that one point covers.
    step: u64,
    points: Vec<Point>,
    first: Option<Moment>,
    /// Since when the screen stands still at the end.
    still: Option<Moment>,
    quiet: Vec<Stretch>,
    /// The first size and when it was said, and the last one.
    opening: Option<(Moment, (u16, u16))>,
    closing: Option<(u16, u16)>,
    pub gaps: Vec<Gap>,
}

/// One look at a segment. Only the survey is kept for every segment: facts can
/// be as long as the segment is.
pub(super) struct Look {
    pub survey: Survey,
    /// For each keyframe; the first one has nothing before it.
    pub before: Vec<Before>,
    /// Entries whose frame is right and whose content is not, each time up to
    /// the next keyframe.
    pub damages: Vec<Damage>,
}

impl Survey {
    pub fn of(segment: &Segment) -> Look {
        let head = segment.head();
        let lasts = head.last.at.since(head.first.at);
        let step = QUIET_MS.max(lasts / MAX_POINTS + 1);
        let mut survey = Self {
            reads: true,
            start: head.first.at,
            step,
            points: vec![Point::default(); (lasts / step + 1) as usize],
            ..Self::default()
        };
        let (mut before, mut damages) = (Vec::new(), Vec::new());
        let (mut read, mut sight, mut facts) = (head.first, Sight::default(), Facts::default());
        for key in 0..head.keys.len() {
            before.push(Before {
                size: sight.size(),
                facts: facts.clone(),
            });
            for entry in stretch(segment, key, read.seq) {
                (read.at, read.seq) = (entry.at, entry.seq + 1);
                if let Some(event) = entry.event {
                    survey.take(entry.at, event, &mut sight, &mut facts);
                }
            }
            let next = head.keys.get(key + 1);
            let end = next.map_or(head.last, |next| Cursor {
                at: next.at,
                seq: next.seq,
            });
            if read.seq != end.seq {
                damages.push(Damage {
                    kind: DamageKind::Unreadable,
                    from: read.at,
                    to: end.at,
                    seqs: read.seq..end.seq,
                });
                read = end;
            }
        }
        survey.closing = sight.size();
        survey.whole = damages.is_empty();
        Look {
            survey,
            before,
            damages,
        }
    }

    fn take(&mut self, at: Moment, event: Event, sight: &mut Sight, facts: &mut Facts) {
        let bytes = match &event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.len(),
            _ => 0,
        };
        if sight.changes(&event) {
            self.change(at, bytes, sight.still_from(at, &event));
        }
        if self.opening.is_none() {
            self.opening = sight.size().map(|size| (at, size));
        }
        if let Event::Gap(gap) = event {
            self.gap(gap);
        }
        facts.note(at, event);
    }

    fn change(&mut self, at: Moment, bytes: usize, still: Moment) {
        let point = (at.since(self.start) / self.step) as usize;
        if let Some(point) = self.points.get_mut(point) {
            let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
            point.bytes = point.bytes.saturating_add(bytes);
            point.changes = point.changes.saturating_add(1);
        }
        self.first.get_or_insert(at);
        if let Some(since) = self.still.filter(|since| at.since(*since) >= self.step) {
            self.quiet.push(Stretch {
                from: since,
                to: at,
            });
        }
        self.still = Some(still);
    }

    fn gap(&mut self, gap: Gap) {
        if self.gaps.len() < MAX_GAPS {
            self.gaps.push(gap);
        } else if let Some(last) = self.gaps.last_mut() {
            last.from = last.from.min(gap.from);
            last.to = last.to.max(gap.to);
            last.lines = None;
        }
    }

    /// The first change for a screen that had this size before, which becomes
    /// the one after the segment.
    pub fn first_change(&self, size: &mut (u16, u16)) -> Option<Moment> {
        let before = *size;
        *size = self.closing.unwrap_or(before);
        let resized = self.opening.filter(|(_, size)| *size != before);
        resized.map(|(at, _)| at).or(self.first)
    }
}

/// Since when it is certain that every gap is known: every segment after that
/// was read whole, and none is missing. `None` for never.
pub(super) fn gaps_known_from(heads: &[Head], surveys: &[Option<Survey>]) -> Option<Moment> {
    let mut known = None;
    let mut next: Option<&Head> = None;
    for (head, survey) in heads.iter().zip(surveys).rev() {
        let joined = next.is_none_or(|next| next.first.seq == head.last.seq);
        if !joined || !survey.as_ref().is_some_and(|survey| survey.whole) {
            break;
        }
        known = Some(head.first.at);
        next = Some(head);
    }
    known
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
    match gaps_known_from(heads, surveys) {
        Some(from) if from <= span.from => {}
        from => line.mark(span.from, from.unwrap_or(span.to), Known::Provisional),
    }
    for (head, survey) in heads.iter().zip(surveys) {
        match survey {
            Some(survey) => {
                for (at, point) in (0_u64..).zip(&survey.points) {
                    let from = survey.start.plus(at * survey.step);
                    if let Some(part) = line.at(from) {
                        part.bytes = part.bytes.saturating_add(u64::from(point.bytes));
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

    /// The parts that the stretch touches.
    fn between(&mut self, from: Moment, to: Moment) -> &mut [Activity] {
        let end = self.index(to).saturating_add(1).min(self.parts.len());
        let start = self.index(from).min(end);
        &mut self.parts[start..end]
    }

    fn mark(&mut self, from: Moment, to: Moment, known: Known) {
        for part in self.between(from, to) {
            part.known = part.known.max(known);
        }
    }

    /// Spreads a segment's bytes evenly between its keyframes, which follow
    /// each other at equal amounts of output. The head is only a claim: any
    /// number can be in it.
    fn estimate(&mut self, head: &Head) {
        self.mark(head.first.at, head.last.at, Known::Estimated);
        let keys = head.keys.len().max(1) as u64;
        let ends = head.keys.iter().skip(1).map(|key| key.at);
        let mut from = head.keys.first().map_or(head.first.at, |key| key.at);
        for to in ends.chain([head.last.at]) {
            let parts = self.between(from, to);
            let each = head.raw_bytes / keys / parts.len().max(1) as u64;
            for part in parts {
                part.bytes = part.bytes.saturating_add(each);
            }
            from = to;
        }
    }
}

/// Stretches in which nothing changed and nothing may be lost; `gaps` are in
/// the order of their start.
pub(super) fn idle(
    span: Stretch,
    ms: u64,
    heads: &[Head],
    surveys: &[Option<Survey>],
    gaps: &[Gap],
) -> Vec<Stretch> {
    let mut still = Vec::new();
    let mut note = |from: Moment, to: Moment| {
        if from < to {
            still.push(Stretch { from, to });
        }
    };
    // Nothing changed since then, as far as anybody can tell.
    let mut since = span.from;
    let mut size = None;
    let mut end = heads.first().map(|head| head.first);
    for (head, survey) in heads.iter().zip(surveys) {
        if let Some(end) = end.filter(|end| end.seq != head.first.seq) {
            // Nobody knows what happened in the hole.
            note(since, end.at);
            (since, size) = (head.first.at, None);
        }
        end = Some(head.last);
        let Some(survey) = survey.as_ref().filter(|survey| survey.whole) else {
            note(since, head.first.at);
            (since, size) = (head.last.at, None);
            continue;
        };
        if let Some((at, opening)) = survey.opening
            && size.is_some_and(|size| size != opening)
        {
            note(since, at);
            since = at;
        }
        size = survey.closing;
        if let (Some(first), Some(last)) = (survey.first, survey.still) {
            note(since, first);
            let quiet = survey.quiet.iter();
            quiet.for_each(|quiet| note(quiet.from, quiet.to));
            since = last;
        }
    }
    note(since, span.to);
    let mut idle = without(&still, gaps);
    idle.retain(|stretch| stretch.ms() >= ms.max(1));
    idle
}

/// What the gaps leave of the stretches; both are in order.
fn without(stretches: &[Stretch], gaps: &[Gap]) -> Vec<Stretch> {
    let mut left = Vec::new();
    let mut next = 0;
    // The end of the gaps that began before the place looked at.
    let mut covered = Moment::default();
    for stretch in stretches {
        let mut from = stretch.from;
        while let Some(gap) = gaps.get(next).filter(|gap| gap.from < stretch.to) {
            from = from.max(covered);
            if from < gap.from {
                left.push(Stretch { from, to: gap.from });
                from = gap.from;
            }
            covered = covered.max(gap.to);
            next += 1;
        }
        from = from.max(covered);
        if from < stretch.to {
            left.push(Stretch {
                from,
                to: stretch.to,
            });
        }
    }
    left
}
