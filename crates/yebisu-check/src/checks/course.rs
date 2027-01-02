//! Checks about a value over time: what it was at a moment, between which bounds it
//! stayed, whether it went on growing, and whether something came faster.
use super::{
    Fact, Lack, Pattern, Seen, Verdict,
    facts::{alike, before, course, is_withheld},
    words,
};
use serde_json::Value;

/// The fact had this value right before the first `moment`.
pub(super) fn was(seen: &Seen<'_>, fact: &Fact, value: &Value, moment: &Pattern) -> Verdict {
    let Some(hit) = seen.first(moment) else {
        return Verdict::Pending;
    };
    match before(seen, fact, hit) {
        None => Verdict::Pending,
        Some(found) if is_withheld(&found) => Verdict::undecided(
            "a text that could name a saved host was withheld",
            [seen.seq(hit)],
        ),
        Some(found) if alike(value, &found, 0.0) => Verdict::Pass,
        Some(found) => Verdict::fail(
            format!("{} was {found}, wanted {value}", words(fact)),
            [seen.seq(hit)],
        ),
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bounds<'a> {
    pub(super) at_least: Option<f64>,
    pub(super) at_most: Option<f64>,
    pub(super) given: &'a Pattern,
    pub(super) until: Option<&'a Pattern>,
}

/// Every value of the fact from `given` on was between the bounds, the one it had at
/// that moment included.
pub(super) fn between(seen: &Seen<'_>, fact: &Fact, bounds: Bounds<'_>) -> Verdict {
    let Some(from) = seen.first(bounds.given) else {
        return Verdict::Pending;
    };
    let end = bounds
        .until
        .map(|until| seen.hits(until).into_iter().find(|hit| *hit > from));
    let to = end.flatten().unwrap_or(seen.events.len());
    let all = course(seen, fact, from, to);
    for (at, value) in &all {
        let Some(number) = value.as_f64() else {
            continue;
        };
        if bounds.at_least.is_some_and(|least| number < least)
            || bounds.at_most.is_some_and(|most| number > most)
        {
            return Verdict::fail(
                format!("{} was {value}", words(fact)),
                [seen.seq(at.unwrap_or(from))],
            );
        }
    }
    let known = all.iter().any(|(_, value)| value.is_number());
    if known && end != Some(None) {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// From `given` to `until` the number went up, with no pause longer than `gap_ms`,
/// and never down.
pub(super) fn grows(
    seen: &Seen<'_>,
    fact: &Fact,
    gap_ms: u64,
    given: &Pattern,
    until: &Pattern,
) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let end = seen.hits(until).into_iter().find(|hit| *hit > from);
    let to = end.unwrap_or(seen.events.len());
    let mut last: Option<f64> = None;
    let mut since = seen.events[from].ms;
    let mut grew = false;
    for (at, value) in course(seen, fact, from, to) {
        let (Some(number), Some(at)) = (value.as_f64(), at) else {
            last = value.as_f64().or(last);
            continue;
        };
        if last.is_some_and(|last| number < last) {
            return Verdict::fail(
                format!("{} went down to {value}", words(fact)),
                [seen.seq(at)],
            );
        }
        if last.is_none_or(|last| number > last) {
            let pause = seen.events[at].ms.saturating_sub(since);
            if pause > gap_ms {
                return Verdict::fail(
                    format!("{} stood still for {pause} ms", words(fact)),
                    [seen.seq(at)],
                );
            }
            grew |= last.is_some();
            since = seen.events[at].ms;
        }
        last = Some(number);
    }
    let over = end
        .and_then(|end| seen.events.get(end))
        .map_or(seen.now, |event| event.ms);
    let pause = over.saturating_sub(since);
    if pause > gap_ms {
        return Verdict::fail(
            format!("{} stood still for {pause} ms", words(fact)),
            [seen.seq(from)],
        );
    }
    if end.is_some() && grew {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// The time between two `what`, in the middle of all of them, was shorter after
/// `across` than before it.
pub(super) fn faster(seen: &Seen<'_>, what: &Pattern, across: &Pattern) -> Verdict {
    let Some(turn) = seen.first(across) else {
        return Verdict::Pending;
    };
    let hits = seen.hits(what);
    let middle = |hits: Vec<usize>| {
        let mut gaps: Vec<u64> = hits
            .windows(2)
            .filter_map(|pair| match pair {
                [one, next] => Some(seen.events[*next].ms - seen.events[*one].ms),
                _ => None,
            })
            .collect();
        gaps.sort_unstable();
        (gaps.len() >= 2)
            .then(|| gaps.get(gaps.len() / 2).copied())
            .flatten()
    };
    let (slow, fast): (Vec<usize>, Vec<usize>) = hits.into_iter().partition(|hit| *hit < turn);
    match (middle(slow), middle(fast)) {
        (Some(slow), Some(fast)) if fast < slow => Verdict::Pass,
        (Some(slow), Some(fast)) => Verdict::fail(
            format!("it came every {slow} ms, and then every {fast} ms"),
            [seen.seq(turn)],
        ),
        _ => Verdict::Pending,
    }
}

/// What is missing for a check that looks at a fact from `given` to `until`.
pub(super) fn lack(seen: &Seen<'_>, given: &Pattern, until: Option<&Pattern>) -> Lack {
    match (seen.first(given), until) {
        (None, _) => Lack::of(given),
        (Some(_), Some(until)) => Lack::wanted(seen, until),
        (Some(_), None) => Lack::Unknown,
    }
}
