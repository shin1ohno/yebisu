//! What only has to be written down. It says nothing about yebisu: it proves
//! that the observation was made.
use super::{Fact, Pattern, Seen, Verdict, during, facts, keys, state, stream};
use crate::event::Event;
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
    };
    found
        .filter(|value| !value.is_null())
        .unwrap_or_else(|| json!("none"))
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
            _ => Vec::new(),
        }
    }
}
