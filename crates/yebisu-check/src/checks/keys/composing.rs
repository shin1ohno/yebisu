//! What each press gave while marked text or a field of yebisu takes the keys.
//! Of such a press only the release is known, so its effect has to lie before
//! that.
use super::for_terminal;
use crate::{
    checks::{Seen, Verdict},
    event::{Event, KeyPhase, Origin, Outcome, Received, Stamped, WITHHELD, base, chord},
};
use serde_json::Value;
use std::collections::VecDeque;

/// Two effects this close come from one press, unless they show by themselves
/// that they are two ([`is_another`]): a conversion may be marked twice, first
/// the text and then the clause.
const SAME_MS: u64 = 30;
/// An effect this much older than a release belongs to no press that is still
/// to be released: the hand rolls from key to key faster.
const ROLL_MS: u64 = 250;
/// A host may note its receipt a moment after the release.
const RECEIPT_MS: u64 = 250;

/// Whether a key gives something whenever it is pressed. Others may find
/// nothing to do: a space or an arrow with a single candidate, Escape in an
/// empty field.
fn always_gives(key: &str) -> bool {
    matches!(key, "enter" | "backspace") || key.chars().count() == 1
}

/// Whether the event is what a press gave.
fn gives(event: &Event) -> bool {
    match event {
        Event::Mark { accepted, .. } => *accepted,
        Event::Commit { accepted, text, .. } => *accepted && !text.is_empty(),
        // Received text comes from a confirmation, which was counted.
        Event::Received { what, .. } => matches!(
            what,
            Received::Key {
                phase: KeyPhase::Down,
                ..
            }
        ),
        Event::Screen { .. } => held(event).is_some(),
        _ => false,
    }
}

/// What a field of yebisu holds now, when the event says so.
fn held(event: &Event) -> Option<&Value> {
    match event {
        Event::Screen { key, value } if key.ends_with(".query") || key.ends_with(".text") => {
            Some(value)
        }
        _ => None,
    }
}

/// Whether `now` comes from another press than `before`, however close they are:
/// a hand that rolls from key to key presses two within a few milliseconds.
fn is_another(before: &Event, now: &Event) -> bool {
    match (before, now) {
        (Event::Mark { text: old, .. }, Event::Mark { text: new, .. }) => {
            !old.is_empty() && !new.is_empty() && old != new
        }
        // Each letter typed without marks is handed over by itself.
        (
            Event::Commit {
                composing: false, ..
            },
            Event::Commit {
                composing: false, ..
            },
        ) => true,
        _ => false,
    }
}

/// A press by its release.
struct Press {
    seq: u64,
    chord: String,
}

/// The presses in the order of their release, and the first that gave nothing.
fn match_up(events: &[Stamped]) -> (usize, Option<Press>) {
    // Effects that no press has claimed yet.
    let mut given: VecDeque<u64> = VecDeque::new();
    let mut last: Option<u64> = None;
    // The last text that UIKit handed over.
    let mut text: Option<&Event> = None;
    let mut released: Option<u64> = None;
    // A receipt that a release before it has claimed.
    let mut claimed: Option<usize> = None;
    // What a field holds, and whether a text was handed over since it said so.
    let mut field: Option<&Value> = None;
    let mut untold = false;
    // Presses that yebisu or the system took for itself.
    let mut elsewhere: Vec<String> = Vec::new();
    let mut count = 0;
    for (index, event) in events.iter().enumerate() {
        if gives(&event.event) {
            if text == Some(&event.event) && matches!(event.event, Event::Mark { .. }) {
                continue; // UIKit said the same once more: no press did that.
            }
            if let Some(value) = held(&event.event) {
                let old = field.replace(value);
                // A field that opened or closed shows no text.
                let empty = |held: Option<&Value>| held.is_none_or(|v| v.is_null() || v == "");
                let none = value.is_null() || old == Some(value) || (empty(old) && value == "");
                if std::mem::take(&mut untold) || none {
                    continue; // Or it is the same press, a frame later.
                }
            }
            let handed = matches!(event.event, Event::Mark { .. } | Event::Commit { .. });
            untold |= handed;
            let another = handed && text.is_some_and(|text| is_another(text, &event.event));
            if (another || last.is_none_or(|last| event.ms > last + SAME_MS))
                && claimed != Some(index)
            {
                given.push_back(event.ms);
            }
            last = Some(event.ms);
            if handed {
                text = Some(&event.event);
            }
            continue;
        }
        if let Event::Discard { .. } = event.event {
            text = None; // The same mark after it is a new one.
        }
        let Event::Key {
            phase,
            chord: name,
            origin: Origin::Hardware,
            outcome,
            ..
        } = &event.event
        else {
            continue;
        };
        let name = chord(name);
        let key = base(&name).to_owned();
        if *phase != KeyPhase::Up {
            let taken = for_terminal(&name, outcome).is_none()
                || matches!(outcome, Outcome::Command(_))
                // In a field Return runs something, and types nothing.
                || (key == "enter" && *outcome == Outcome::Field)
                || name == "ctrl-space";
            if taken && !elsewhere.contains(&key) {
                elsewhere.push(key);
            }
            continue;
        }
        if let Some(taken) = elsewhere.iter().position(|taken| *taken == key) {
            elsewhere.remove(taken);
            continue;
        }
        let held = name.strip_suffix(key.as_str()).unwrap_or_default();
        if ["alt-", "cmd-", "fn-"].iter().any(|m| held.contains(m)) || name == "ctrl-space" {
            continue;
        }
        let nothing = field.is_some_and(|field| field == "" || field == WITHHELD);
        let sure = always_gives(&key) && !(key == "backspace" && nothing);
        // What is left from before the last release was for a key that the hand
        // still held then, unless that is long ago: then a press gave it twice.
        if let Some(released) = released.filter(|released| event.ms > released + ROLL_MS) {
            given.retain(|ms| *ms > released);
        }
        released = Some(event.ms);
        let mut found = given.pop_front().is_some();
        if !found && sure {
            claimed = receipt_after(&events[index + 1..], event.ms).map(|later| index + 1 + later);
            found = claimed.is_some();
        }
        given.retain(|ms| ms + ROLL_MS >= event.ms);
        count += usize::from(sure);
        if sure && !found {
            let press = Press {
                seq: event.seq,
                chord: name,
            };
            return (count, Some(press));
        }
    }
    (count, None)
}

/// Where a host noted the key right after its release.
fn receipt_after(later: &[Stamped], released: u64) -> Option<usize> {
    later
        .iter()
        .take_while(|event| event.ms <= released + RECEIPT_MS)
        .take_while(|event| !matches!(event.event, Event::Key { .. }))
        .position(|event| matches!(event.event, Event::Received { .. }))
}

pub(in crate::checks) fn each_press(seen: &Seen<'_>, min: usize) -> Verdict {
    match match_up(seen.events) {
        (_, Some(lost)) if seen.now > released_at(seen, lost.seq) + RECEIPT_MS => Verdict::fail(
            format!("the press of {} gave nothing", lost.chord),
            [lost.seq],
        ),
        (count, None) if min > 0 && count >= min => Verdict::Pass,
        _ => Verdict::Pending,
    }
}

fn released_at(seen: &Seen<'_>, seq: u64) -> u64 {
    let event = seen.events.iter().find(|event| event.seq == seq);
    event.map_or(0, |event| event.ms)
}

/// The first press that gave nothing: its number in the record and its name.
pub(in crate::checks) fn first_lost(events: &[Stamped]) -> Option<(u64, String)> {
    match_up(events).1.map(|lost| (lost.seq, lost.chord))
}
