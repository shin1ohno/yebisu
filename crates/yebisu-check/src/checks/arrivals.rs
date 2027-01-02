//! What many quick presses left at the hosts, in the three ways in which it can be
//! wrong: one is missing, they came in another order, or the chord behind the text
//! overtook it. `each_press_once` says all of it at once.
use super::{LOST_MS, Seen, Verdict, keys, stream};
use crate::event::{Event, KeyPhase, Origin, Received, chord};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrival {
    /// Every press is among what came.
    Complete,
    /// What came is in the order of the hand, whatever is missing.
    InOrder,
    /// The chord came once for each press of it, behind what was typed before it and
    /// before what was typed after it.
    ChordInPlace,
}

/// The characters and keys of the hand, and those that came, in the record's order.
struct Both {
    pressed: Vec<String>,
    came: Vec<String>,
    /// The last press and the events of both, for a failure.
    last: u64,
    at: Vec<u64>,
}

fn both(seen: &Seen<'_>) -> Both {
    let mut found = Both {
        pressed: Vec::new(),
        came: Vec::new(),
        last: 0,
        at: Vec::new(),
    };
    for event in keys::causal(seen) {
        match &event.event {
            Event::Key {
                phase: KeyPhase::Down,
                chord: name,
                origin: Origin::Hardware,
                outcome,
                ..
            } => {
                let name = chord(name);
                if keys::for_terminal(&name, outcome).is_none() {
                    continue;
                }
                found.pressed.push(match stream::typed(&name) {
                    Some(typed) => typed.to_lowercase().collect(),
                    None => format!("<{name}>"),
                });
                found.last = event.ms;
                found.at.push(event.seq);
            }
            Event::Received {
                what: what @ (Received::Text(_) | Received::Key { .. }),
                ..
            } => {
                let units = stream::units(what, false);
                // Caps Lock is not part of a key's name.
                found
                    .came
                    .extend(units.iter().map(|unit| unit.to_lowercase()));
                found.at.push(event.seq);
            }
            _ => {}
        }
    }
    found
}

/// The first of `wanted` that `all` does not hold as often.
fn missing<'a>(wanted: &'a [String], all: &[String]) -> Option<&'a String> {
    let times = |list: &[String], one: &String| list.iter().filter(|other| *other == one).count();
    wanted
        .iter()
        .find(|one| times(all, one) < times(wanted, one))
}

/// What of `came` stands in another place than the hand gave it: the first that
/// cannot be read on from the one before it.
fn out_of_order<'a>(pressed: &[String], came: &'a [String]) -> Option<&'a String> {
    let mut rest = pressed.iter();
    came.iter().find(|unit| !rest.any(|press| press == *unit))
}

pub(super) fn judge(seen: &Seen<'_>, what: Arrival, min: usize, name: Option<&str>) -> Verdict {
    let found = both(seen);
    let name = name.map(|name| format!("<{}>", chord(name)));
    let times = |list: &[String]| {
        let name = name.as_ref();
        list.iter()
            .filter(|one| name.is_none_or(|name| *one == name))
            .count()
    };
    if min == 0 || times(&found.pressed) < min {
        return Verdict::Pending;
    }
    let arrived = missing(&found.pressed, &found.came).is_none();
    // Something may still be on its way.
    let waits = !arrived && seen.now <= found.last + LOST_MS;
    let why = match what {
        Arrival::Complete => missing(&found.pressed, &found.came)
            .filter(|_| !waits)
            .map(|unit| format!("{unit:?} did not arrive as often as it was pressed")),
        Arrival::InOrder => out_of_order(&found.pressed, &found.came)
            .map(|unit| format!("{unit:?} came out of order: {}", found.came.concat())),
        Arrival::ChordInPlace => {
            let Some(name) = &name else {
                return Verdict::Pending;
            };
            displaced(&found, name, waits)
        }
    };
    match why {
        Some(why) => Verdict::fail(why, found.at),
        None if waits => Verdict::Pending,
        None => Verdict::Pass,
    }
}

/// Why the chord is not where the hand pressed it.
fn displaced(found: &Both, name: &String, waits: bool) -> Option<String> {
    let parts = |list: &[String]| -> Vec<Vec<String>> {
        list.split(|one| one == name)
            .map(<[String]>::to_vec)
            .collect()
    };
    let (pressed, came) = (parts(&found.pressed), parts(&found.came));
    if came.len() > pressed.len() {
        return Some(format!("{name} came {} times", came.len() - 1));
    }
    if came.len() < pressed.len() && !waits {
        return Some(format!(
            "{name} came {} times, it was pressed {} times",
            came.len() - 1,
            pressed.len() - 1
        ));
    }
    let mut both = pressed.iter().zip(&came);
    both.find_map(|(pressed, came)| {
        let strange = missing(came, pressed)?;
        Some(format!("{strange:?} came on the other side of {name}"))
    })
}
