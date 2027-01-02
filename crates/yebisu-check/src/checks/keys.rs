//! Checks about the hand on a keyboard: what each press gave on the receiving
//! side. They compare both ends, so a key lost or doubled anywhere between
//! UIKit and the host shows, and a slip of the finger does not look like one.
use super::{LOST_MS, Seen, Verdict, lack::is_release, seen::RACE_MS, stream};
use crate::event::{Event, Field, KeyPhase, Origin, Outcome, Received, Stamped, base, chord};
use std::collections::VecDeque;

pub(super) mod composing;

/// A repeat that left before the release may still arrive this long after it.
const IN_FLIGHT_MS: u64 = 250;
/// iPadOS repeats a held letter by itself after its repeat delay: it hands the
/// letter over again, without another press. A doubled one was handed over once.
const LETTER_REPEAT_MS: u64 = 250;
/// Repeats come every 33 ms. A held key that gave none for this long stopped
/// repeating, whatever a slow frame does.
const REPEAT_GAP_MS: u64 = 400;
/// The first repeat comes 500 ms after the press.
const FIRST_REPEAT_MS: u64 = 1200;

/// A press or repeat of a hardware key that should reach the terminal.
struct Press {
    seq: u64,
    ms: u64,
    chord: String,
    repeat: bool,
    /// Only the layout knows what this key types: Option with a key, or a key
    /// that is not on every keyboard (`¥`). A dead key types nothing by itself.
    free: bool,
    /// The key went up again.
    released: bool,
}

/// The events with each received input after its cause. A host notes what it
/// received on its own thread, which may be a moment before the key handler
/// notes what it did with the key.
pub(super) fn causal<'a>(seen: &Seen<'a>) -> Vec<&'a Stamped> {
    let mut events: Vec<&Stamped> = seen.events.iter().collect();
    events.sort_by_key(|event| match event.event {
        Event::Received { .. } => event.ms + RACE_MS,
        _ => event.ms,
    });
    events
}

/// Whether the terminal gets this chord as a character or a key, and not the
/// app or the system; `Some(true)` when only the layout knows the character.
pub(super) fn for_terminal(chord: &str, outcome: &Outcome) -> Option<bool> {
    let held = chord.strip_suffix(base(chord))?;
    if held.contains("cmd-") || held.contains("fn-") {
        return None;
    }
    if held.contains("alt-") || !chord.is_ascii() {
        return match outcome {
            Outcome::InputMethod => Some(true),
            Outcome::Terminal => Some(false),
            _ => None,
        };
    }
    Some(false)
}

/// Takes the text of `unit` from what UIKit handed over, if it is there.
fn take(handed: &mut Vec<&str>, unit: &str) -> bool {
    let text = character(unit);
    let found = handed.iter().position(|handed| {
        let mut chars = handed.chars();
        text.is_some() && chars.next() == text && chars.next().is_none()
    });
    found.map(|found| handed.remove(found)).is_some()
}

/// The character `unit` stands for, unless it is a key.
fn character(unit: &str) -> Option<char> {
    if unit == "<lt>" {
        return Some('<');
    }
    let mut chars = unit.chars();
    chars.next().filter(|_| chars.next().is_none())
}

/// Whether `unit` is what this press gives.
fn gives(press: &Press, unit: &str) -> bool {
    match (stream::typed(&press.chord), character(unit)) {
        // Caps Lock is not part of the name.
        (Some(typed), Some(char)) => typed.eq_ignore_ascii_case(&char),
        // A shifted symbol key is named by its unshifted character on some
        // layouts.
        (None, Some(char)) => {
            press.chord.starts_with("shift-")
                && base(&press.chord).chars().count() == 1
                && char.is_ascii_punctuation()
        }
        (_, None) => {
            unit == format!("<{}>", press.chord)
                || (press.repeat && unit == format!("<{}:repeat>", press.chord))
        }
    }
}

fn lost(press: &Press, now: u64) -> bool {
    now > press.ms + LOST_MS
}

fn gave_nothing(press: &Press) -> Verdict {
    Verdict::fail(
        format!("the press of {} gave nothing", press.chord),
        [press.seq],
    )
}

/// Every character key and terminal key pressed on the hardware keyboard gave
/// exactly one input, in the order of the hand.
pub(super) fn each_press_once(seen: &Seen<'_>, min: usize) -> Verdict {
    let mut waiting: VecDeque<Press> = VecDeque::new();
    let mut last: Option<Press> = None;
    let mut count = 0;
    // Letters that UIKit handed over and no host has received yet.
    let mut handed: Vec<&str> = Vec::new();
    for event in causal(seen) {
        match &event.event {
            // The input method keeps the presses of a composition to itself.
            Event::Mark { text, .. } if !text.is_empty() && !event.event.is_refused_leftover() => {
                return Verdict::Pending;
            }
            Event::Commit {
                field: Field::Terminal,
                text,
                accepted: true,
                ..
            } => handed.push(text),
            Event::Key {
                phase,
                chord: name,
                origin: Origin::Hardware,
                outcome,
                ..
            } => {
                let name = chord(name);
                if *phase == KeyPhase::Up {
                    for press in last.iter_mut().chain(&mut waiting) {
                        press.released |= base(&press.chord) == base(&name);
                    }
                    continue;
                }
                let Some(free) = for_terminal(&name, outcome) else {
                    continue;
                };
                let elsewhere = match outcome {
                    Outcome::Command(ran) => format!("ran {ran}"),
                    Outcome::Field => "went into a field of yebisu".to_owned(),
                    Outcome::Dropped(why) => format!("was refused: {why}"),
                    // Swallowed is a loss, which shows when nothing arrives.
                    Outcome::Terminal | Outcome::InputMethod | Outcome::Swallowed => String::new(),
                };
                if !elsewhere.is_empty() {
                    return Verdict::fail(format!("the press of {name} {elsewhere}"), [event.seq]);
                }
                count += usize::from(!free);
                waiting.push_back(Press {
                    seq: event.seq,
                    ms: event.ms,
                    chord: name,
                    repeat: *phase == KeyPhase::Repeat,
                    free,
                    released: false,
                });
            }
            Event::Received {
                what: what @ (Received::Text(_) | Received::Key { .. }),
                ..
            } => {
                for unit in stream::units(what, false) {
                    let next = waiting.iter().position(|press| !press.free);
                    if let Some(next) = next
                        && gives(&waiting[next], &unit)
                        && !lost(&waiting[next], event.ms)
                    {
                        // A dead key before it typed nothing.
                        last = waiting.drain(..=next).next_back();
                        take(&mut handed, &unit);
                        continue;
                    }
                    if character(&unit).is_some() && next != Some(0) && !waiting.is_empty() {
                        last = waiting.pop_front();
                        continue;
                    }
                    // Text no key types: an emoji from the picker.
                    if !unit.is_ascii() {
                        continue;
                    }
                    let repeated = last.as_ref().is_some_and(|last| {
                        !last.released
                            && stream::typed(&last.chord).is_some()
                            && gives(last, &unit)
                            && event.ms >= last.ms + LETTER_REPEAT_MS
                    });
                    if repeated && take(&mut handed, &unit) {
                        continue;
                    }
                    return match next.and_then(|next| waiting.get(next)) {
                        // This input is a later press of the same key.
                        Some(press) if lost(press, event.ms) => gave_nothing(press),
                        Some(press) => Verdict::fail(
                            format!("the press of {} gave {unit:?}", press.chord),
                            [press.seq, event.seq],
                        ),
                        None => {
                            Verdict::fail(format!("{unit:?} came without a press"), [event.seq])
                        }
                    };
                }
            }
            _ => {}
        }
    }
    match waiting.iter().find(|press| !press.free) {
        Some(press) if lost(press, seen.now) => gave_nothing(press),
        None if min > 0 && count >= min => Verdict::Pass,
        _ => Verdict::Pending,
    }
}

/// One hold of a key, as the app and as the hosts saw it.
#[derive(Default)]
struct Hold {
    pressed: u64,
    repeats: usize,
    released: Option<u64>,
    /// Presses, repeats and releases that reached a host.
    presses_in: usize,
    repeats_in: usize,
    releases_in: usize,
    /// When the press and the last repeat reached a host.
    last_in: u64,
    /// The key was held this long without a repeat.
    silent: Option<u64>,
}

impl Hold {
    /// Whether everything the key gave arrived.
    fn complete(&self) -> bool {
        self.presses_in == 1 && self.repeats_in == self.repeats
    }

    /// The key was still held at `ms`; notes a pause that was too long.
    fn held_until(&mut self, ms: u64) {
        let pause = ms.saturating_sub(self.last_in);
        let longest = match self.repeats_in {
            0 => FIRST_REPEAT_MS,
            _ => REPEAT_GAP_MS,
        };
        if self.presses_in > 0 && pause > longest {
            self.silent = Some(self.silent.unwrap_or(0).max(pause));
        }
    }
}

/// The key gave one press, then repeats for as long as it was held, each of
/// which reached a host once, and nothing after it was let go. A host that
/// wants releases gets one.
pub(super) fn repeats_until_release(
    seen: &Seen<'_>,
    name: &str,
    min: usize,
    from: Origin,
) -> Verdict {
    let wanted = chord(name);
    let mut holds: Vec<Hold> = Vec::new();
    for event in causal(seen) {
        match &event.event {
            Event::Key {
                phase,
                chord: name,
                origin,
                outcome,
                ..
            } if *origin == from => {
                let name = chord(name);
                match phase {
                    KeyPhase::Down if name == wanted => holds.push(Hold {
                        pressed: event.seq,
                        ..Hold::default()
                    }),
                    KeyPhase::Repeat if name == wanted => {
                        let Some(hold) = holds.last_mut() else {
                            continue;
                        };
                        if hold.released.is_some() {
                            return Verdict::fail("repeated after the release", [event.seq]);
                        }
                        hold.repeats += usize::from(!matches!(outcome, Outcome::Dropped(_)));
                    }
                    KeyPhase::Up if base(&name) == base(&wanted) => {
                        if let Some(hold) = holds.last_mut()
                            && hold.released.is_none()
                        {
                            hold.released = Some(event.ms);
                            hold.held_until(event.ms);
                        }
                    }
                    _ => {}
                }
            }
            Event::Received {
                what:
                    Received::Key {
                        chord: name,
                        phase: KeyPhase::Up,
                    },
                ..
            } if base(&chord(name)) == base(&wanted) => {
                let hold = holds.last_mut().filter(|hold| hold.released.is_some());
                let Some(hold) = hold.filter(|hold| hold.releases_in == 0) else {
                    return Verdict::fail(
                        format!("a release of {wanted} came without one"),
                        [event.seq],
                    );
                };
                hold.releases_in += 1;
            }
            Event::Received {
                what: Received::Key { chord: name, phase },
                ..
            } if chord(name) == wanted => {
                let Some(hold) = holds.last_mut() else {
                    return Verdict::fail(format!("{wanted} came without a press"), [event.seq]);
                };
                if let Some(up) = hold.released
                    && event.ms > up + IN_FLIGHT_MS
                {
                    return Verdict::fail(
                        format!("still repeating {} ms after the release", event.ms - up),
                        [event.seq],
                    );
                }
                if *phase == KeyPhase::Down {
                    hold.presses_in += 1;
                } else {
                    if hold.released.is_none() {
                        hold.held_until(event.ms);
                    }
                    hold.repeats_in += 1;
                }
                hold.last_in = event.ms;
                if hold.presses_in > 1 || hold.repeats_in > hold.repeats {
                    return Verdict::fail(
                        format!(
                            "{} presses and {} repeats arrived for 1 and {}",
                            hold.presses_in, hold.repeats_in, hold.repeats
                        ),
                        [hold.pressed, event.seq],
                    );
                }
            }
            _ => {}
        }
    }
    for hold in &holds {
        if let Some(ms) = hold.silent {
            return Verdict::fail(
                format!("{wanted} was held for {ms} ms without a repeat"),
                [hold.pressed],
            );
        }
        if let Some(up) = hold.released
            && !hold.complete()
            && seen.now > up + LOST_MS
        {
            return Verdict::fail(
                format!(
                    "{} presses and {} repeats arrived for 1 and {}",
                    hold.presses_in, hold.repeats_in, hold.repeats
                ),
                [hold.pressed],
            );
        }
    }
    let settled = holds
        .iter()
        .all(|hold| hold.released.is_some() && hold.complete());
    if min > 0 && settled && holds.iter().any(|hold| hold.repeats_in >= min) {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

pub(super) fn hardware_typing(seen: &Seen<'_>, min: usize) -> Verdict {
    let released = seen
        .events
        .iter()
        .filter(|event| is_release(&event.event))
        .count();
    if min > 0 && released >= min {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// The hand let go of the modifier while the key of `name` was still down.
/// Only a stimulus: it never fails.
pub(super) fn modifier_first(seen: &Seen<'_>, name: &str) -> Verdict {
    let wanted = chord(name);
    let key = base(&wanted);
    let mut down = false;
    let mut let_go = false;
    for event in seen.events {
        match &event.event {
            Event::Key {
                phase,
                chord: name,
                origin: Origin::Hardware,
                ..
            } => {
                let name = chord(name);
                match phase {
                    KeyPhase::Down if name == wanted => (down, let_go) = (true, false),
                    KeyPhase::Up if down && base(&name) == key => {
                        if let_go || name != wanted {
                            return Verdict::Pass;
                        }
                        down = false;
                    }
                    _ => {}
                }
            }
            Event::Modifiers {
                ctrl,
                alt,
                shift,
                cmd,
                ..
            } => {
                let held = [
                    ("ctrl-", ctrl),
                    ("alt-", alt),
                    ("shift-", shift),
                    ("cmd-", cmd),
                ];
                let_go |= held
                    .iter()
                    .any(|(name, held)| wanted.contains(name) && !**held);
            }
            _ => {}
        }
    }
    Verdict::Pending
}
