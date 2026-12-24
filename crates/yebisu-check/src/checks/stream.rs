//! The received input as one line of text, and the checks that compare it.
//!
//! Notation: committed text stands for itself; a key is `<ctrl-c>`, a repeat
//! `<up:repeat>`, a release `<ctrl-c:up>`; a paste is `<paste:TEXT>`, an image
//! `<image>`, anything else `<raw:HEX>`. A literal `<` is written `<lt>`.
//! In an expected stream, `{commit}` stands for the next text that the input
//! method confirmed, because the owner may pick another spelling than ours.
use super::{Pattern, Seen, Verdict};
use crate::event::{At, Event, KeyPhase, Received, Stamped};

const COMMIT: &str = "{commit}";

fn literal(text: &str) -> String {
    text.replace('<', "<lt>")
}

/// One received input in the notation; releases are left out unless asked for.
pub fn token(what: &Received, releases: bool) -> Option<String> {
    Some(match what {
        Received::Text(text) => literal(text),
        Received::Paste(text) => format!("<paste:{}>", literal(text)),
        Received::Image { .. } => "<image>".to_owned(),
        Received::Raw(hex) => format!("<raw:{hex}>"),
        Received::Key { chord, phase } => match phase {
            KeyPhase::Down => format!("<{chord}>"),
            KeyPhase::Repeat => format!("<{chord}:repeat>"),
            KeyPhase::Up if releases => format!("<{chord}:up>"),
            KeyPhase::Up => return None,
        },
    })
}

/// What the practice hosts received, as one line.
pub fn line(events: &[Stamped], releases: bool) -> String {
    received(events)
        .filter_map(|(_, _, what)| token(what, releases))
        .collect()
}

fn received(events: &[Stamped]) -> impl Iterator<Item = (u64, &At, &Received)> {
    events.iter().filter_map(|event| match &event.event {
        Event::Received { at, what } => Some((event.seq, at, what)),
        _ => None,
    })
}

/// `expected` with each `{commit}` replaced by the confirmed texts in order.
/// `None` while a confirmation is still missing.
fn fill(expected: &str, seen: &Seen<'_>) -> (String, bool) {
    let mut commits = seen.events.iter().filter_map(|event| match &event.event {
        Event::Commit {
            text,
            composing: true,
            accepted: true,
            ..
        } => Some(literal(text)),
        _ => None,
    });
    let mut filled = String::new();
    let mut parts = expected.split(COMMIT);
    filled.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let Some(text) = commits.next() else {
            return (filled, false);
        };
        filled.push_str(&text);
        filled.push_str(part);
    }
    (filled, true)
}

pub(super) fn receives(
    seen: &Seen<'_>,
    expected: &str,
    at: Option<&str>,
    releases: bool,
) -> Verdict {
    let mut pane: Option<&At> = None;
    for (seq, place, _) in received(seen.events) {
        if at.is_some_and(|at| place.to_string() != at) {
            return Verdict::fail(format!("{place} received input"), [seq]);
        }
        if let Some(first) = pane
            && first != place
        {
            return Verdict::fail(format!("both {first} and {place} received input"), [seq]);
        }
        pane = Some(place);
    }
    let got = line(seen.events, releases);
    let (wanted, complete) = fill(expected, seen);
    if got == wanted && complete && !got.is_empty() {
        return Verdict::Pass;
    }
    if wanted.starts_with(&got) {
        return Verdict::Pending;
    }
    if !complete && got.starts_with(&wanted) {
        // Input arrived for a confirmation the input path never reported.
        return Verdict::fail(
            format!("received {got:?} before the input method confirmed it"),
            received(seen.events).map(|(seq, _, _)| seq),
        );
    }
    Verdict::fail(
        format!("received {got:?}, wanted {wanted:?}"),
        received(seen.events).map(|(seq, _, _)| seq),
    )
}

pub(super) fn receives_nothing(
    seen: &Seen<'_>,
    given: &Pattern,
    until: Option<&Pattern>,
) -> Verdict {
    let Some(from) = seen.first(given) else {
        return Verdict::Pending;
    };
    let end = until.and_then(|until| seen.hits(until).into_iter().find(|index| *index > from));
    let events = &seen.events[from..end.unwrap_or(seen.events.len())];
    let leaked: Vec<u64> = received(events).map(|(seq, _, _)| seq).collect();
    if !leaked.is_empty() {
        return Verdict::fail(format!("received {:?}", line(events, true)), leaked);
    }
    if until.is_some() && end.is_none() {
        return Verdict::Pending;
    }
    Verdict::Pass
}
