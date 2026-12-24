//! Checks about how often, in which order and around what something happened.
use super::{Fact, Pattern, Seen, Times, Verdict};
use crate::event::{Event, KeyPhase, Stamped};
use serde_json::{Value, json};

pub(super) fn seen(seen: &Seen<'_>, what: &Pattern, times: Times) -> Verdict {
    let hits = seen.hits(what);
    match times {
        Times::Exactly(n) if hits.len() > n => Verdict::fail(
            format!("happened {} times, wanted {n}", hits.len()),
            hits.iter().map(|hit| seen.seq(*hit)),
        ),
        Times::Exactly(n) | Times::AtLeast(n) if hits.len() < n => Verdict::Pending,
        // "Exactly 0" needs a stimulus: use `never`.
        Times::Exactly(0) => Verdict::Pending,
        _ => Verdict::Pass,
    }
}

pub(super) fn never(seen: &Seen<'_>, what: &Pattern, given: &Pattern) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let hits: Vec<u64> = seen
        .hits(what)
        .into_iter()
        .filter(|hit| *hit > from)
        .map(|hit| seen.seq(hit))
        .collect();
    if hits.is_empty() {
        Verdict::Pass
    } else {
        Verdict::fail(format!("happened {} times, wanted none", hits.len()), hits)
    }
}

pub(super) fn follows(
    seen: &Seen<'_>,
    first: &Pattern,
    then: &Pattern,
    ms: Option<u64>,
) -> Verdict {
    let causes = seen.hits(first);
    let effects = seen.hits(then);
    if causes.is_empty() {
        return Verdict::Pending;
    }
    let mut next = 0;
    for cause in causes {
        while effects.get(next).is_some_and(|effect| *effect <= cause) {
            next += 1;
        }
        let Some(effect) = effects.get(next) else {
            return Verdict::Pending;
        };
        let took = seen.events[*effect].ms - seen.events[cause].ms;
        if ms.is_some_and(|ms| took > ms) {
            return Verdict::fail(
                format!("took {took} ms"),
                [seen.seq(cause), seen.seq(*effect)],
            );
        }
        next += 1;
    }
    Verdict::Pass
}

/// The last value of a fact in `events`, as JSON; `None` when never recorded.
fn value(fact: &Fact, events: &[Stamped]) -> Option<Value> {
    events
        .iter()
        .rev()
        .find_map(|event| match (fact, &event.event) {
            (Fact::Rows, Event::Geometry { rows, .. }) => Some(json!(rows)),
            (Fact::Columns, Event::Geometry { columns, .. }) => Some(json!(columns)),
            (
                Fact::Composition,
                Event::Mark {
                    text,
                    selected,
                    accepted: true,
                    ..
                },
            ) => Some(json!([text, selected])),
            (Fact::Composition, Event::Commit { .. } | Event::Discard { .. }) => {
                Some(json!(["", null]))
            }
            (Fact::Focus, Event::Focus { field, takes_text }) => Some(json!([field, takes_text])),
            (Fact::Selection, Event::Selection { text, .. }) => Some(json!(text)),
            (
                Fact::Generation(host),
                Event::Link {
                    host: at,
                    generation,
                    ..
                },
            ) if host == at => Some(json!(generation)),
            (Fact::Screen(key), Event::Screen { key: at, value }) if key == at => {
                Some(value.clone())
            }
            _ => None,
        })
}

/// The fact before the event at `index` of the gesture.
fn before(seen: &Seen<'_>, fact: &Fact, index: usize) -> Option<Value> {
    value(fact, &seen.events[..index]).or_else(|| value(fact, seen.before))
}

pub(super) fn kept(seen: &Seen<'_>, fact: &Fact, across: &Pattern) -> Verdict {
    let hits = seen.hits(across);
    if hits.is_empty() {
        return Verdict::Pending;
    }
    for hit in hits {
        let Some(old) = before(seen, fact, hit) else {
            return Verdict::Pending;
        };
        // The event itself may carry the fact (a geometry with its rows).
        if let Some(new) = value(fact, &seen.events[hit..])
            && new != old
        {
            return Verdict::fail(format!("was {old}, became {new}"), [seen.seq(hit)]);
        }
    }
    Verdict::Pass
}

pub(super) fn changed(seen: &Seen<'_>, fact: &Fact, across: &Pattern) -> Verdict {
    let Some(hit) = seen.hits(across).last().copied() else {
        return Verdict::Pending;
    };
    let (Some(old), Some(new)) = (before(seen, fact, hit), value(fact, &seen.events[hit..])) else {
        return Verdict::Pending;
    };
    // It may still change: a contradiction is only what the gesture ends with.
    if old == new {
        Verdict::Pending
    } else {
        Verdict::Pass
    }
}

pub(super) fn is(seen: &Seen<'_>, fact: &Fact, wanted: &Value, given: &Pattern) -> Verdict {
    if seen.first(given).is_none() {
        return Verdict::Pending;
    }
    match value(fact, seen.events).or_else(|| value(fact, seen.before)) {
        Some(found) if found == *wanted => Verdict::Pass,
        _ => Verdict::Pending,
    }
}

pub(super) fn moved(seen: &Seen<'_>, fact: &Fact, fewer: bool, across: &Pattern) -> Verdict {
    let Some(hit) = seen.first(across) else {
        return Verdict::Pending;
    };
    let old = before(seen, fact, hit).and_then(|value| value.as_f64());
    let new = value(fact, &seen.events[hit..]).and_then(|value| value.as_f64());
    match (old, new) {
        (Some(old), Some(new)) if old == new => Verdict::Pending,
        (Some(old), Some(new)) if (new < old) == fewer => Verdict::Pass,
        (Some(old), Some(new)) => {
            Verdict::fail(format!("went from {old} to {new}"), [seen.seq(hit)])
        }
        _ => Verdict::Pending,
    }
}

pub(super) fn repeats(seen: &Seen<'_>, chord: &str, min: usize) -> Verdict {
    let mut held = false;
    let mut count = 0;
    let mut done = false;
    for event in seen.events {
        let Event::Key {
            phase, chord: key, ..
        } = &event.event
        else {
            continue;
        };
        if key != chord {
            continue;
        }
        match phase {
            KeyPhase::Down => {
                held = true;
                count = 0;
            }
            KeyPhase::Repeat if held => count += 1,
            KeyPhase::Repeat => return Verdict::fail("repeated after the release", [event.seq]),
            KeyPhase::Up => {
                done |= held && count >= min;
                held = false;
            }
        }
    }
    if done && !held {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

pub(super) fn answer(seen: &Seen<'_>, question: &str, wanted: &[String]) -> Verdict {
    let last = seen
        .events
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            Event::Answer {
                question: to,
                choice,
            } if to == question => Some((event.seq, choice)),
            _ => None,
        });
    match last {
        None => Verdict::Pending,
        Some((_, choice)) if wanted.contains(choice) => Verdict::Pass,
        Some((seq, choice)) => Verdict::fail(format!("the owner saw: {choice}"), [seq]),
    }
}

pub(super) fn auto(seen: &Seen<'_>, name: &str) -> Verdict {
    let last = seen
        .events
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            Event::Auto {
                name: ran,
                ok,
                detail,
            } if ran == name => Some((event.seq, *ok, detail)),
            _ => None,
        });
    match last {
        None => Verdict::Pending,
        Some((_, true, _)) => Verdict::Pass,
        Some((seq, false, detail)) => Verdict::fail(detail.clone(), [seq]),
    }
}

pub(super) fn no_stall(seen: &Seen<'_>, ms: u64, given: &Pattern) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let slow = seen.events[from..]
        .iter()
        .find_map(|event| match event.event {
            Event::Stall { ms: took } if took > ms => Some((event.seq, took)),
            _ => None,
        });
    slow.map_or(Verdict::Pass, |(seq, took)| {
        Verdict::fail(format!("a frame took {took} ms"), [seq])
    })
}
