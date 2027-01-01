//! When did supervision stop: the stretches in which a terminal that started
//! others showed nothing while one of them worked.

use super::{
    Fact, Silence, Span, State,
    history::History,
    tasks::{self, Word},
    words,
};
use crate::model::{Moment, Place};

/// Shorter silences are thinking, or waiting for a build.
const QUIET_MS: u64 = 30 * 60_000;
/// After a gap a program has drawn its screen anew within this time.
const REDRAW_MS: u64 = 15_000;
/// Soon after its last drawing a program reports why it stops, or ends.
const SETTLE_MS: u64 = 60_000;

/// One helper: its name and when it worked.
pub(super) struct Helper {
    pub name: String,
    pub spans: Vec<Span>,
}

pub(super) struct Unwatched {
    /// The last thing the supervisor showed before.
    pub place: Place,
    pub from: Moment,
    pub to: Moment,
    pub fact: Fact,
}

/// `blind` are the stretches in which the supervisor was not recorded: what it
/// did then is not known, unless `same` finds that it did nothing. `to` is the end
/// of the night.
pub(super) fn unwatched(
    supervisor: &History,
    helpers: &[Helper],
    blind: &[(Moment, Moment)],
    to: Moment,
    same: &mut dyn FnMut(Moment, Moment) -> bool,
) -> Vec<Unwatched> {
    let mut found = Vec::new();
    for (from, until) in silences(supervisor, blind, to, same) {
        let mut names = Vec::new();
        let mut work: Vec<(Moment, Moment)> = Vec::new();
        for helper in helpers {
            let before = work.len();
            work.extend(
                at_work(&helper.spans)
                    .map(|(start, end)| (start.max(from), end.min(until)))
                    .filter(|(start, end)| end > start),
            );
            // One that was done as the silence began is not what ran meanwhile.
            let long: u64 = work[before..].iter().map(|(a, b)| b.since(*a)).sum();
            if long >= SETTLE_MS {
                names.push(helper.name.clone());
            }
        }
        let (Some(start), Some(end)) = (
            work.iter().map(|(start, _)| *start).min(),
            work.iter().map(|(_, end)| *end).max(),
        ) else {
            continue;
        };
        if together(work) < QUIET_MS {
            continue;
        }
        let back = until < to;
        let (why, said) = why(supervisor, from.plus(SETTLE_MS));
        let place = supervisor
            .shown_before(from)
            .unwrap_or_else(|| supervisor.first());
        found.push(Unwatched {
            place,
            from: start,
            to: end,
            fact: Fact::Unwatched {
                from: start,
                to: end,
                back,
                why,
                said,
                helpers: names,
            },
        });
    }
    found
}

/// When somebody worked. Who works before a gap and after it did so in between.
pub(super) fn at_work(spans: &[Span]) -> impl Iterator<Item = (Moment, Moment)> {
    let works = |at: Option<usize>| {
        let span = at.and_then(|at| spans.get(at));
        span.is_some_and(|span| span.0 == State::Working)
    };
    let all = spans.iter().enumerate();
    all.filter(move |(at, span)| {
        let through = span.0 == State::Gap && works(at.checked_sub(1)) && works(Some(at + 1));
        through || works(Some(*at))
    })
    .map(|(_, span)| (span.1, span.2))
}

/// Gaps of one terminal after which its screen is looked at.
const GAPS: u32 = 64;
/// Rows that may differ between two screens of a program that did nothing: a
/// clock, the directory in its heading.
const RESTLESS: usize = 2;

/// Whether a program showed the same after a gap as before it.
pub(super) fn is_same(before: &[String], after: &[String]) -> bool {
    let rows = |screen: &[String]| -> Vec<String> {
        let rows = screen.iter().map(|row| words::squeeze(row));
        rows.filter(|row| !row.is_empty()).collect()
    };
    let (before, after) = (rows(before), rows(after));
    let other = |some: &[String], all: &[String]| {
        some.iter().filter(|row| !all.contains(row)).count() <= RESTLESS
    };
    !before.is_empty() && other(&before, &after) && other(&after, &before)
}

/// Stretches without anything drawn, as long as they can matter. A gap belongs to
/// one when nothing happened in it, and ends it otherwise.
fn silences(
    supervisor: &History,
    blind: &[(Moment, Moment)],
    to: Moment,
    same: &mut dyn FnMut(Moment, Moment) -> bool,
) -> Vec<(Moment, Moment)> {
    let mut quiet = Vec::new();
    let mut last = supervisor.from;
    // A program draws everything anew when its terminal comes back. That belongs
    // to the gap: what it shows then tells whether it did anything.
    let mut blind = blind.to_vec();
    for stretch in &supervisor.shown {
        let (first, end) = (stretch.first.at, stretch.last.at);
        let gap = blind.partition_point(|(_, until)| *until <= first);
        let gap = gap.checked_sub(1).and_then(|gap| blind.get_mut(gap));
        let redraws = |until: Moment| end.since(until) <= REDRAW_MS;
        if let Some(gap) = gap.filter(|gap| redraws(gap.1)) {
            gap.1 = end;
            continue;
        }
        quiet.push((last, first));
        last = end;
    }
    quiet.push((last, to));
    // Nobody asks for the screens of a stretch that is too short anyway.
    quiet.retain(|(start, end)| end.since(*start) >= QUIET_MS);
    let mut found = Vec::with_capacity(quiet.len());
    let mut left = GAPS;
    for (first, end) in quiet {
        let mut start = first;
        for (from, until) in blind.iter().filter(|gap| gap.1 > first && gap.0 < end) {
            let open = *until >= end || *from <= start || left == 0;
            left = left.saturating_sub(1);
            if open || !same(*from, *until) {
                found.push((start, (*from).max(start)));
                start = (*until).min(end);
            }
        }
        found.push((start, end));
    }
    found.retain(|(start, end)| end.since(*start) >= QUIET_MS);
    found
}

/// The time covered by overlapping stretches.
fn together(mut stretches: Vec<(Moment, Moment)>) -> u64 {
    stretches.sort_unstable();
    let mut covered = 0_u64;
    let mut reached = Moment(0);
    for (start, end) in stretches {
        let start = start.max(reached);
        covered = covered.saturating_add(end.since(start));
        reached = reached.max(end);
    }
    covered
}

/// Why it was silent, and what it had said about itself.
fn why(supervisor: &History, at: Moment) -> (Silence, String) {
    if supervisor
        .ended
        .as_ref()
        .is_some_and(|end| end.place.at <= at)
    {
        return (Silence::Ended, String::new());
    }
    let last = tasks::statuses(supervisor)
        .take_while(|(place, _)| place.at <= at)
        .filter_map(|(_, status)| Some((tasks::word(status)?, status)))
        .last();
    let Some((word, status)) = last else {
        return (Silence::Unknown, String::new());
    };
    let why = match word {
        Word::Blocked => Silence::Waited,
        Word::Error => Silence::Failed,
        Word::Done | Word::Idle => Silence::Idle,
        Word::Working => Silence::Hung,
        Word::Gone => Silence::Unknown,
    };
    (why, words::quote(status.map_or("", |status| &status.msg)))
}
