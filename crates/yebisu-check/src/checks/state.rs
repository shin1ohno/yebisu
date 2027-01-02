//! Checks about how often, in which order and around what something happened.
use super::{
    Fact, Pattern, Seen, Times, Verdict,
    facts::{alike, before, course, is_withheld, now},
    pattern::under,
};
use crate::{
    catalog::Question,
    event::{Event, Stamped, TouchPhase},
};
use serde_json::Value;

/// Something happened that may be what the check is about: its text was withheld.
fn withheld(seen: &Seen<'_>, at: &[usize]) -> Verdict {
    Verdict::undecided(
        "a text that could name a saved host was withheld",
        at.iter().map(|hit| seen.seq(*hit)),
    )
}

pub(super) fn seen(seen: &Seen<'_>, what: &Pattern, times: Times) -> Verdict {
    let hits = seen.hits(what);
    match times {
        // Nothing would be needed to pass: use `never`, which has a stimulus.
        Times::Exactly(0) | Times::AtLeast(0) => Verdict::Pending,
        Times::Exactly(n) if hits.len() > n => Verdict::fail(
            format!("happened {} times, wanted {n}", hits.len()),
            hits.iter().map(|hit| seen.seq(*hit)),
        ),
        Times::Exactly(n) | Times::AtLeast(n) if hits.len() < n => Verdict::Pending,
        Times::Exactly(_) => match seen.maybe(what) {
            more if more.is_empty() => Verdict::Pass,
            more => withheld(seen, &more),
        },
        Times::AtLeast(_) => Verdict::Pass,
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
    if !hits.is_empty() {
        return Verdict::fail(format!("happened {} times, wanted none", hits.len()), hits);
    }
    let mut maybe = seen.maybe(what);
    maybe.retain(|hit| *hit > from);
    if maybe.is_empty() {
        Verdict::Pass
    } else {
        withheld(seen, &maybe)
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
        // What was withheld in between may have been it.
        let end = effects.get(next).copied().unwrap_or(usize::MAX);
        let mut maybe = seen.maybe(then);
        maybe.retain(|hit| (cause + 1..end).contains(hit));
        let Some(effect) = effects.get(next) else {
            if !maybe.is_empty() {
                return withheld(seen, &maybe);
            }
            let waited = seen.now.saturating_sub(seen.events[cause].ms);
            return match ms {
                Some(ms) if waited > ms => Verdict::fail(
                    format!("nothing followed within {ms} ms"),
                    [seen.seq(cause)],
                ),
                _ => Verdict::Pending,
            };
        };
        let took = seen.events[*effect].ms - seen.events[cause].ms;
        if ms.is_some_and(|ms| took > ms) {
            if !maybe.is_empty() {
                return withheld(seen, &maybe);
            }
            return Verdict::fail(
                format!("took {took} ms"),
                [seen.seq(cause), seen.seq(*effect)],
            );
        }
        next += 1;
    }
    Verdict::Pass
}

/// Each finger that went up on a part, and the request that came before the next one.
pub(super) fn aims(seen: &Seen<'_>, on: &str, method: &str) -> Verdict {
    let lifts: Vec<(usize, &str)> = seen
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| {
            matches!(
                event.event,
                Event::Touch {
                    phase: TouchPhase::Ended,
                    ..
                }
            )
        })
        .filter_map(|(index, _)| Some((index, *under(seen, on, index).first()?)))
        .collect();
    let mut open = lifts.is_empty();
    for (number, (lift, part)) in lifts.iter().enumerate() {
        let end = lifts
            .get(number + 1)
            .map_or(seen.events.len(), |(next, _)| *next);
        let asked: Vec<(u64, Option<&str>)> = seen.events[*lift..end]
            .iter()
            .filter_map(|event| match &event.event {
                Event::Request {
                    method: called,
                    target,
                    ..
                } if called == method => Some((event.seq, target.as_deref())),
                _ => None,
            })
            .collect();
        // `row:h1/w2` is the space `w2`, `row:h1/agent/p3` the pane `p3`.
        let name = part.rsplit('/').next();
        match asked.as_slice() {
            [] => open = true,
            [(_, target)] if *target == name => {}
            [(seq, target)] => {
                let why = format!("the finger was on {part}, and {method} asked for {target:?}");
                return Verdict::fail(why, [seen.seq(*lift), *seq]);
            }
            all => {
                let why = format!("one finger on {part} gave {} requests", all.len());
                return Verdict::fail(why, all.iter().map(|(seq, _)| *seq));
            }
        }
    }
    if open {
        Verdict::Pending
    } else {
        Verdict::Pass
    }
}

pub(super) fn kept(
    seen: &Seen<'_>,
    fact: &Fact,
    across: &Pattern,
    until: Option<&Pattern>,
) -> Verdict {
    let hits = seen.hits(across);
    if hits.is_empty() {
        return Verdict::Pending;
    }
    let ends = until.map(|until| seen.hits(until));
    let mut open = false;
    let mut hidden = false;
    for (index, hit) in hits.iter().copied().enumerate() {
        let Some(old) = before(seen, fact, hit) else {
            return Verdict::Pending;
        };
        let end = ends
            .iter()
            .flatten()
            .copied()
            .find(|end| *end > hit)
            .into_iter()
            .chain(hits.get(index + 1).copied())
            .min();
        open = ends.is_some() && end.is_none();
        hidden |= is_withheld(&old);
        // Every value counts, not only the last: a terminal that shrinks and
        // grows again was not kept. The event itself may carry the fact (a
        // geometry with its rows).
        for (at, new) in course(seen, fact, hit, end.unwrap_or(seen.events.len())) {
            if let Some(at) = at
                && new != old
            {
                return Verdict::fail(
                    format!("was {old}, became {new}"),
                    [seen.seq(hit), seen.seq(at)],
                );
            }
        }
    }
    if hidden {
        // The same word stands for whatever was withheld.
        withheld(seen, &hits)
    } else if open {
        Verdict::Pending
    } else {
        Verdict::Pass
    }
}

/// The last value that was told from the event at `from` on.
fn since(seen: &Seen<'_>, fact: &Fact, from: usize) -> Option<Value> {
    let last = course(seen, fact, from, seen.events.len()).pop();
    last.filter(|(at, _)| at.is_some()).map(|(_, value)| value)
}

pub(super) fn changed(seen: &Seen<'_>, fact: &Fact, across: &Pattern) -> Verdict {
    let Some(hit) = seen.hits(across).last().copied() else {
        return Verdict::Pending;
    };
    let (Some(old), Some(new)) = (before(seen, fact, hit), since(seen, fact, hit)) else {
        return Verdict::Pending;
    };
    // It may still change: a contradiction is only what the gesture ends with.
    if old == new {
        Verdict::Pending
    } else {
        Verdict::Pass
    }
}

/// What a fact is compared with.
#[derive(Clone, Copy)]
pub(super) struct Wanted<'a> {
    pub(super) value: Option<&'a Value>,
    pub(super) same_as: Option<&'a Fact>,
    pub(super) as_before: Option<&'a Pattern>,
    pub(super) slack: f32,
}

impl Wanted<'_> {
    /// `None` while the record does not hold it.
    pub(super) fn of(&self, seen: &Seen<'_>, fact: &Fact) -> Option<Value> {
        match (self.value, self.same_as, self.as_before) {
            (Some(value), _, _) => Some(value.clone()),
            (None, Some(other), _) => now(seen, other),
            (None, None, Some(pattern)) => before(seen, fact, seen.first(pattern)?),
            (None, None, None) => None,
        }
    }
}

pub(super) fn is(seen: &Seen<'_>, fact: &Fact, wanted: Wanted<'_>, given: &Pattern) -> Verdict {
    if seen.first(given).is_none() {
        return Verdict::Pending;
    }
    match (wanted.of(seen, fact), now(seen, fact)) {
        // Of two withheld texts nobody knows whether they are the same.
        (Some(wanted_now), Some(found))
            if alike(&wanted_now, &found, f64::from(wanted.slack)) && !is_withheld(&wanted_now) =>
        {
            Verdict::Pass
        }
        _ => Verdict::Pending,
    }
}

pub(super) fn moved(seen: &Seen<'_>, fact: &Fact, fewer: bool, across: &Pattern) -> Verdict {
    let Some(hit) = seen.first(across) else {
        return Verdict::Pending;
    };
    let old = before(seen, fact, hit).and_then(|value| value.as_f64());
    let new = since(seen, fact, hit).and_then(|value| value.as_f64());
    match (old, new) {
        (Some(old), Some(new)) if old == new => Verdict::Pending,
        (Some(old), Some(new)) if (new < old) == fewer => Verdict::Pass,
        (Some(old), Some(new)) => {
            Verdict::fail(format!("went from {old} to {new}"), [seen.seq(hit)])
        }
        _ => Verdict::Pending,
    }
}

/// Where in `seen` the question is asked now: from its `when` to the next
/// `holds_until`, positions of the gesture. A question without `when` is asked
/// all the time. Once it holds no more, the next `when` asks it anew.
fn asked(seen: &Seen<'_>, question: &Question) -> Option<(usize, Option<usize>)> {
    let Some(when) = &question.when else {
        return Some((0, None));
    };
    let ends = question
        .holds_until
        .as_ref()
        .map(|until| seen.hits(until))
        .unwrap_or_default();
    let mut last: Option<(usize, Option<usize>)> = None;
    for begin in seen.hits(when) {
        if last.is_some_and(|(_, end)| end.is_none_or(|end| begin < end)) {
            continue;
        }
        last = Some((begin, ends.iter().copied().find(|end| *end > begin)));
    }
    last
}

/// How the reason of an answer that fails a claim begins; the choice's id follows.
pub const OWNER_SAW: &str = "the owner saw: ";

/// Whether an answer given now would count.
pub(crate) fn is_asked(seen: &Seen<'_>, question: &Question) -> bool {
    asked(seen, question).is_some_and(|(_, end)| end.is_none())
}

/// Whether its moment has passed.
pub(crate) fn is_over(seen: &Seen<'_>, question: &Question) -> bool {
    asked(seen, question).is_some_and(|(_, end)| end.is_some())
}

/// The owner's last answer that counts: given while the question was asked, for
/// the last time it was.
pub(crate) fn answered<'a>(seen: &Seen<'a>, question: &str) -> Option<&'a Stamped> {
    let all = seen.whole_gesture();
    let (from, to) = match seen.question(question) {
        Some(question) => asked(&all, question)?,
        None => (0, None),
    };
    let first = seen.events.first()?.seq;
    all.events[from..to.unwrap_or(all.events.len())]
        .iter()
        .rev()
        .find(|event| {
            event.seq >= first
                && matches!(&event.event, Event::Answer { question: to, .. } if to == question)
        })
}

pub(super) fn answer(
    seen: &Seen<'_>,
    question: &str,
    wanted: &[String],
    unsure: &[String],
) -> Verdict {
    let Some(stamped) = answered(seen, question) else {
        return Verdict::Pending;
    };
    match &stamped.event {
        Event::Answer { choice, .. } if wanted.contains(choice) => Verdict::Pass,
        Event::Answer { choice, .. } if !unsure.contains(choice) => {
            Verdict::fail(format!("{OWNER_SAW}{choice}"), [stamped.seq])
        }
        _ => Verdict::Pending,
    }
}

/// What the check `name` found when it passed.
pub(super) fn measured(seen: &Seen<'_>, name: &str) -> Option<String> {
    let mut results = seen.events.iter().rev();
    results.find_map(|event| match &event.event {
        Event::Auto {
            name: ran,
            ok: true,
            detail,
            ..
        } if ran == name && !detail.is_empty() => Some(detail.clone()),
        _ => None,
    })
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
                open,
            } if ran == name => Some((event.seq, *ok, *open, detail)),
            _ => None,
        });
    match last {
        None => Verdict::Pending,
        Some((_, true, ..)) => Verdict::Pass,
        // It found nothing to judge.
        Some((seq, false, true, detail)) => Verdict::undecided(detail.clone(), [seq]),
        Some((seq, false, false, detail)) => Verdict::fail(detail.clone(), [seq]),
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
