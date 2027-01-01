//! Checks about marked text: its clause, where the candidate window was told
//! to go, and what became of it.
use super::{Fact, Pattern, Seen, Verdict, facts::before, keys::causal, stream};
use crate::event::{Event, Field, KeyPhase, Origin, Outcome, Received, Stamped, base, chord};

pub(super) mod candidate;
pub(super) mod clause;
pub(super) mod dropped;

/// A press that both cancels a composition and reaches the terminal does so in
/// one go; the next press of a hand comes later than this.
const SAME_PRESS_MS: u64 = 60;
/// While marked text is open only the release of a key shows, within this time
/// of what its press did.
const TAP_MS: u64 = 1000;

type Clause = Option<(usize, usize)>;

fn utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The part of `text` between two UTF-16 positions; `None` when one of them is
/// not between two characters.
pub(super) fn slice(text: &str, start: usize, end: usize) -> Option<&str> {
    let byte = |wanted: usize| {
        let mut units = 0;
        for (index, char) in text.char_indices() {
            if units == wanted {
                return Some(index);
            }
            units += char.len_utf16();
        }
        (units == wanted).then_some(text.len())
    };
    text.get(byte(start)?..byte(end)?)
}

/// A clause that is neither the whole text nor touching its end.
fn is_middle(text: &str, clause: Clause) -> bool {
    clause.is_some_and(|(start, end)| start > 0 && start < end && end < utf16(text))
}

/// What happened to the marked text of a field, however UIKit reported it.
enum Step<'a> {
    /// The marked text is now this.
    Shown { text: &'a str, clause: Clause },
    /// It was confirmed as this and left for its field.
    Confirmed(&'a str),
    /// The input method ended it without a text.
    Cancelled,
    /// yebisu threw it away.
    Discarded(&'a str),
    /// yebisu refused marked text or a confirmation.
    Refused,
    /// Text without marked text: typed, or handed over a second time.
    Plain(&'a str),
}

fn step(event: &Event, wanted: Field) -> Option<Step<'_>> {
    Some(match event {
        Event::Mark {
            field,
            text,
            selected,
            accepted,
            retired,
            ..
        } if *field == wanted => match (text.as_str(), accepted) {
            // What a replaced text client still says has to be refused.
            (_, false) if *retired => return None,
            ("", _) => Step::Cancelled,
            (text, true) => Step::Shown {
                text,
                clause: *selected,
            },
            (_, false) => Step::Refused,
        },
        Event::Commit {
            field,
            text,
            composing,
            accepted,
            retired,
            ..
        } if *field == wanted => match (text.as_str(), composing, accepted) {
            (_, _, false) if *retired => return None,
            ("", true, _) => Step::Cancelled,
            ("", false, _) => return None,
            (_, _, false) => Step::Refused,
            (text, true, true) => Step::Confirmed(text),
            (text, false, true) => Step::Plain(text),
        },
        Event::Discard { field, why } if *field == wanted => Step::Discarded(why),
        _ => return None,
    })
}

/// The steps of one field's marked text with the events that brought them.
fn steps<'a>(seen: &Seen<'a>, field: Field) -> impl Iterator<Item = (&'a Stamped, Step<'a>)> {
    seen.events
        .iter()
        .filter_map(move |event| Some((event, step(&event.event, field)?)))
}

/// The text a host received with this event.
fn text_in(event: &Event) -> Option<String> {
    let Event::Received { what, .. } = event else {
        return None;
    };
    match what {
        Received::Text(text) => Some(text.clone()),
        Received::Key { chord: name, phase } if *phase != KeyPhase::Up => {
            stream::typed(&chord(name)).map(String::from)
        }
        _ => None,
    }
}

/// UIKit's side alone: whether yebisu took the text is not asked here.
pub(super) fn middle_clause(seen: &Seen<'_>, wanted: Field) -> Verdict {
    let found = seen.events.iter().any(|event| {
        matches!(&event.event, Event::Mark { field, text, selected, .. }
            if *field == wanted && is_middle(text, *selected))
    });
    if found {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// The marked text was not thrown away or refused before it was confirmed. The
/// input method may empty it: a hand that deletes everything starts again.
pub(super) fn stays_marked(seen: &Seen<'_>, field: Field) -> Verdict {
    let mut open = false;
    let mut confirmed = false;
    for (event, step) in steps(seen, field) {
        match step {
            Step::Shown { .. } => open = true,
            Step::Cancelled => open = false,
            Step::Confirmed(_) => {
                confirmed |= open;
                open = false;
            }
            Step::Discarded(why) if open => {
                return Verdict::fail(format!("the marked text was dropped: {why}"), [event.seq]);
            }
            Step::Refused => {
                return Verdict::fail("marked text or its confirmation was refused", [event.seq]);
            }
            Step::Discarded(_) | Step::Plain(_) => {}
        }
    }
    if confirmed && !open {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// `across` happened `times` times over open marked text, which came out of it
/// with the same text and clause and was confirmed afterwards.
pub(super) fn survives(seen: &Seen<'_>, field: Field, across: &Pattern, times: usize) -> Verdict {
    let hits = seen.hits(across);
    let mut open: Option<(&str, Clause)> = None;
    let mut crossed = 0;
    let mut confirmed = false;
    for (index, event) in seen.events.iter().enumerate() {
        if hits.contains(&index) && open.is_some() {
            crossed += 1;
        }
        let Some(step) = step(&event.event, field) else {
            continue;
        };
        if crossed == 0 {
            open = match step {
                Step::Shown { text, clause } => Some((text, clause)),
                _ => None,
            };
            continue;
        }
        let lost = match step {
            Step::Shown { text, clause } => {
                if open.is_some_and(|open| open != (text, clause)) && !by_hand(seen, index, &hits) {
                    if seen.now < event.ms + TAP_MS {
                        return Verdict::Pending;
                    }
                    return Verdict::fail(
                        format!("the marked text became {text:?} {clause:?} by itself"),
                        [event.seq],
                    );
                }
                open = Some((text, clause));
                continue;
            }
            Step::Confirmed(_) => {
                confirmed = true;
                break;
            }
            Step::Discarded(why) => format!("the marked text was dropped: {why}"),
            Step::Cancelled => "the marked text was lost".to_owned(),
            Step::Refused => "the marked text was refused".to_owned(),
            Step::Plain(_) => "the confirmation found no marked text".to_owned(),
        };
        return Verdict::fail(lost, [event.seq]);
    }
    if times > 0 && crossed >= times && confirmed {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// Whether the hand changed the marked text with the event at `index`. A touch
/// is no reason for it: a hand that turns the iPad touches the glass. The
/// software keyboard shows no keys, so with it only a change right after one of
/// `across` is known to be none of the hand's.
fn by_hand(seen: &Seen<'_>, index: usize, across: &[usize]) -> bool {
    let ms = seen.events[index].ms;
    let pressed = seen.events.iter().any(|event| {
        event.ms.abs_diff(ms) <= TAP_MS
            && matches!(
                event.event,
                Event::Key {
                    origin: Origin::Hardware,
                    ..
                }
            )
    });
    let software = before(seen, &Fact::Keyboard, index).is_some_and(|now| now != "hidden");
    let last = across.iter().rev().find(|hit| **hit < index);
    let later = last.is_some_and(|last| ms > seen.events[*last].ms + TAP_MS);
    pressed || (software && later)
}

/// How often `across` happened over open marked text.
pub(super) fn crossings(seen: &Seen<'_>, field: Field, across: &Pattern) -> usize {
    let hits = seen.hits(across);
    let mut open = false;
    let mut crossed = 0;
    for (index, event) in seen.events.iter().enumerate() {
        crossed += usize::from(open && hits.contains(&index));
        match step(&event.event, field) {
            Some(Step::Shown { .. }) => open = true,
            Some(Step::Plain(_)) | None => {}
            Some(_) => open = false,
        }
    }
    crossed
}

/// The key ended the marked text without a text, and neither reached a host:
/// not while the text was marked and not before the key was pressed again.
pub(super) fn cancelled_by(seen: &Seen<'_>, wanted: Field, name: &str) -> Verdict {
    let name = chord(name);
    let mut open = false;
    let mut cancelled: Option<u64> = None;
    let mut key_up: Option<u64> = None;
    for event in causal(seen) {
        match step(&event.event, wanted) {
            Some(Step::Shown { .. }) => {
                open = true;
                (cancelled, key_up) = (None, None);
            }
            Some(Step::Cancelled) if open => {
                open = false;
                cancelled = Some(event.ms);
                // The input method may answer after a quick tap ended.
                key_up = key_up.filter(|up| event.ms <= up + TAP_MS);
            }
            Some(Step::Discarded(why)) if open => {
                // Whoever empties it, the text is gone; but not by this key.
                return Verdict::fail(
                    format!("yebisu dropped the marked text: {why}"),
                    [event.seq],
                );
            }
            Some(Step::Confirmed(_)) => open = false,
            _ => {}
        }
        match &event.event {
            Event::Key {
                phase,
                chord: pressed,
                outcome,
                ..
            } if base(&chord(pressed)) == base(&name) => {
                let to_terminal = *outcome == Outcome::Terminal && *phase != KeyPhase::Up;
                let same_press =
                    cancelled.is_some_and(|ms| key_up.is_none() && event.ms <= ms + SAME_PRESS_MS);
                if to_terminal && (open || same_press) {
                    return Verdict::fail(
                        format!("the {name} that cancelled also went to the terminal"),
                        [event.seq],
                    );
                }
                if to_terminal && cancelled.is_some() {
                    // The next press; what it gives is not this check's.
                    break;
                }
                if *phase == KeyPhase::Up {
                    key_up = Some(event.ms);
                }
            }
            Event::Received { .. } if open || cancelled.is_some() => {
                return Verdict::fail(
                    format!(
                        "a host received {:?}",
                        stream::line(std::slice::from_ref(event), true)
                    ),
                    [event.seq],
                );
            }
            _ => {}
        }
    }
    if cancelled.is_some() && key_up.is_some() {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// What was confirmed is what was marked at that moment, so the owner read
/// what the host got.
pub(super) fn confirmed_as_marked(seen: &Seen<'_>, field: Field) -> Verdict {
    let mut marked: Option<&str> = None;
    let mut confirmed = false;
    for (event, step) in steps(seen, field) {
        match step {
            Step::Shown { text, .. } => marked = Some(text),
            Step::Confirmed(text) => {
                if marked.take() != Some(text) {
                    return Verdict::fail(
                        format!("{text:?} was confirmed, but it was not the marked text"),
                        [event.seq],
                    );
                }
                confirmed = true;
            }
            _ => marked = None,
        }
    }
    if confirmed {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}
