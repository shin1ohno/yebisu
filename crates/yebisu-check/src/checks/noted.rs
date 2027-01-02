//! What only has to be written down. It says nothing about yebisu: it proves
//! that the observation was made.
use super::{Fact, Pattern, Seen, Verdict, cycle, during, facts, keys, state, stream};
use crate::event::{Event, KeyPhase, Origin, base};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What is written into the result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// Its value at the end.
    Fact(Fact),
    /// How often it happened after `given`, and the last of it.
    Pattern(Pattern),
    /// Everything the hosts received after `given`, in the notation of
    /// [`stream`].
    Received,
    /// The owner's answer.
    Question(String),
    /// The first key of the hardware keyboard after `given` that gave no mark,
    /// no text and no receipt.
    LostPress,
    /// Every key of the hardware keyboard after `given`, in order: the chord, what the
    /// hosts received until the next one (`none` for nothing), and the value that each
    /// of these facts had then.
    Presses(Vec<Fact>),
    /// Every value the fact had from `given` on, in order.
    Values(Fact),
    /// The longest frame after `given`, in milliseconds.
    LongestStall,
    /// By the key that the card asked for in the gesture's cycle: the chords that came.
    Rounds,
    /// The layout of the hardware keyboard, by the keys that typed `(` and `)` after
    /// `given`: iPadOS has no name for it. Without both it is not written down.
    Layout,
}

/// A value that goes into the result: never a bare pass, or a lost first key
/// would read as good.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub name: String,
    pub value: Value,
}

pub(super) fn judge(seen: &Seen<'_>, what: &What, given: &Pattern, unsure: &[String]) -> Verdict {
    if seen.first(given).is_none() {
        return Verdict::Pending;
    }
    let complete = match what {
        What::Question(question) => state::answered(seen, question).is_some_and(|stamped| {
            matches!(&stamped.event, Event::Answer { choice, .. } if !unsure.contains(choice))
        }),
        What::Layout => layout(seen, given).is_some() && seen.is_quiet(),
        _ => seen.is_quiet(),
    };
    if complete {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// The value as it stands; `"none"` when there is none.
pub(super) fn value(seen: &Seen<'_>, what: &What, given: &Pattern) -> Value {
    let from = seen.first(given).unwrap_or(seen.events.len());
    let after = &seen.events[from..];
    let found = match what {
        What::Fact(fact) => facts::now(seen, fact),
        What::Pattern(pattern) => {
            let mut hits = seen.hits(pattern);
            hits.retain(|hit| *hit > from);
            hits.last()
                .map(|last| json!({"times": hits.len(), "last": seen.events[*last].event}))
        }
        What::Received => Some(stream::line(after, true))
            .filter(|line| !line.is_empty())
            .map(Value::from),
        What::Question(question) => {
            state::answered(seen, question).and_then(|stamped| match &stamped.event {
                Event::Answer { choice, .. } => Some(json!(choice)),
                _ => None,
            })
        }
        What::LostPress => keys::composing::first_lost(after).map(|lost| json!(lost.1)),
        What::Presses(facts) => presses(seen, from, facts),
        What::Values(fact) => {
            let all = facts::course(seen, fact, from, seen.events.len());
            let mut values: Vec<Value> = all.into_iter().map(|(_, value)| value).collect();
            values.dedup();
            (!values.is_empty()).then(|| values.into())
        }
        What::LongestStall => {
            let stalls = after.iter().filter_map(|event| match event.event {
                Event::Stall { ms } => Some(ms),
                _ => None,
            });
            stalls.max().map(|ms| json!(ms))
        }
        What::Rounds => cycle::notes(seen),
        What::Layout => layout(seen, given),
    };
    found
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| json!("none"))
}

/// The HID usage of the keys with both signs, and the kind of layout that has them there.
fn layout(seen: &Seen<'_>, given: &Pattern) -> Option<Value> {
    let from = seen.first(given)?;
    let key_of = |sign: &str| {
        seen.events[from..]
            .iter()
            .find_map(|event| match &event.event {
                Event::Key {
                    phase: KeyPhase::Down,
                    origin: Origin::Hardware,
                    usage,
                    characters: Some(typed),
                    ..
                } if typed == sign => *usage,
                _ => None,
            })
    };
    let (open, close) = (key_of("(")?, key_of(")")?);
    // The keys 8, 9 and 0 are 0x25 to 0x27.
    let kind = match (open, close) {
        (0x26, 0x27) => "US",
        (0x25, 0x26) => "Japanese",
        _ => "another",
    };
    Some(json!({"(": open, ")": close, "layout": kind}))
}

/// While marked text is open only the release of a key shows.
fn presses(seen: &Seen<'_>, from: usize, facts: &[Fact]) -> Option<Value> {
    let mut all: Vec<(usize, &str)> = Vec::new();
    let mut down = Vec::new();
    for (index, event) in seen.events.iter().enumerate().skip(from) {
        let Event::Key {
            phase,
            chord,
            origin: Origin::Hardware,
            ..
        } = &event.event
        else {
            continue;
        };
        match phase {
            KeyPhase::Down => {
                down.push(base(chord));
                all.push((index, chord));
            }
            KeyPhase::Repeat => {}
            KeyPhase::Up => match down.iter().position(|key| *key == base(chord)) {
                Some(pressed) => drop(down.remove(pressed)),
                None => all.push((index, chord)),
            },
        }
    }
    let ends = all.iter().skip(1).map(|(index, _)| *index);
    let ends: Vec<usize> = ends.chain([seen.events.len()]).collect();
    let listed = all.iter().zip(ends).map(|((index, chord), end)| {
        let gave = stream::line(&seen.events[*index..end], true);
        let mut entry = serde_json::Map::new();
        entry.insert("key".into(), json!(chord));
        entry.insert(
            "gave".into(),
            json!(if gave.is_empty() { "none" } else { &gave }),
        );
        for fact in facts {
            let value = facts::before(seen, fact, *index);
            entry.insert(super::words(fact), value.unwrap_or_else(|| json!("none")));
        }
        Value::Object(entry)
    });
    let listed: Vec<Value> = listed.collect();
    (!listed.is_empty()).then(|| listed.into())
}

impl super::Check {
    /// What this check writes into the result, and what those inside it write
    /// about each part.
    pub(crate) fn notes(&self, seen: &Seen<'_>) -> Vec<Note> {
        match self {
            Self::Noted {
                name, what, given, ..
            } => vec![Note {
                name: name.clone(),
                value: value(seen, what, given),
            }],
            // What the app measured belongs into the result with the pass.
            Self::Auto { name } => state::measured(seen, name)
                .map(|detail| Note {
                    name: name.clone(),
                    value: json!(detail),
                })
                .into_iter()
                .collect(),
            Self::During {
                from,
                until,
                each,
                checks,
                ..
            } => {
                let parts = during::parts(seen, from, until.as_ref(), *each);
                let several = parts.len() > 1;
                let mut all = Vec::new();
                for (number, part) in parts.iter().enumerate() {
                    let view = part.of(seen);
                    for mut note in checks.iter().flat_map(|check| check.notes(&view)) {
                        if several {
                            note.name = format!("{}, part {}", note.name, number + 1);
                        }
                        all.push(note);
                    }
                }
                all
            }
            Self::InRound { round, checks } => cycle::part(seen, round)
                .map(|part| checks.iter().flat_map(|check| check.notes(&part)).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}
