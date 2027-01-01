//! What each press gave while marked text or a field of yebisu takes the keys.
//! Of such a press only the release is known, so its effect has to lie before
//! that.
use super::for_terminal;
use crate::{
    checks::{Seen, Verdict},
    event::{Event, KeyPhase, Origin, Outcome, Received, Stamped, base, chord},
};
use std::collections::VecDeque;

/// Two effects this close come from one press: a conversion may be marked twice,
/// first the text and then the clause.
const SAME_MS: u64 = 30;
/// A press lasts no longer than this before its release, except when the key is
/// held on purpose.
const PRESS_MS: u64 = 1000;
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
        Event::Screen { key, .. } => key.ends_with(".query") || key.ends_with(".text"),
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
    // Presses that yebisu or the system took for itself.
    let mut elsewhere: Vec<String> = Vec::new();
    let mut count = 0;
    for (index, event) in events.iter().enumerate() {
        if gives(&event.event) {
            if last.is_none_or(|last| event.ms > last + SAME_MS) {
                given.push_back(event.ms);
            }
            last = Some(event.ms);
            continue;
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
        let sure = always_gives(&key);
        given.retain(|ms| ms + PRESS_MS >= event.ms);
        let found = given.pop_front().is_some()
            || (sure && receipt_follows(&events[index + 1..], event.ms));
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

/// Whether a host noted the key right after its release.
fn receipt_follows(later: &[Stamped], released: u64) -> bool {
    later
        .iter()
        .take_while(|event| event.ms <= released + RECEIPT_MS)
        .take_while(|event| !matches!(event.event, Event::Key { .. }))
        .any(|event| matches!(event.event, Event::Received { .. }))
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
