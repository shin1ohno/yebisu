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

/// `blind` are the stretches in which the supervisor was not recorded:
/// nobody can say that it was silent then. `to` is the end of the night.
pub(super) fn unwatched(
    supervisor: &History,
    helpers: &[Helper],
    blind: &[(Moment, Moment)],
    to: Moment,
) -> Vec<Unwatched> {
    let mut found = Vec::new();
    for (from, until) in silences(supervisor, blind, to) {
        let mut names = Vec::new();
        let mut work: Vec<(Moment, Moment)> = Vec::new();
        for helper in helpers {
            let before = work.len();
            work.extend(
                helper
                    .spans
                    .iter()
                    .filter(|span| span.0 == State::Working)
                    .map(|span| (span.1.max(from), span.2.min(until)))
                    .filter(|(start, end)| end > start),
            );
            if work.len() > before {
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

/// Stretches without anything drawn, as long as they can matter.
fn silences(supervisor: &History, blind: &[(Moment, Moment)], to: Moment) -> Vec<(Moment, Moment)> {
    let mut quiet = Vec::new();
    let mut last = supervisor.from;
    for stretch in &supervisor.shown {
        quiet.push((last, stretch.first.at));
        last = stretch.last.at;
    }
    quiet.push((last, to));
    for (from, until) in blind {
        quiet = quiet
            .into_iter()
            .flat_map(|(start, end)| [(start, end.min(*from)), (start.max(*until), end)])
            .collect();
    }
    quiet.retain(|(start, end)| end.since(*start) >= QUIET_MS);
    quiet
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
