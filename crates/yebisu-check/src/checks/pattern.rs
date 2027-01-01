//! Patterns name an event in the catalog.
use super::Seen;
use crate::event::{
    Button, By, Event, Field, KeyPhase, LinkState, Opening, Origin, Phase, Placement, Pointer,
    TouchPhase, Via,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

mod elapsed;
mod needs;
mod plain;
mod touched;

pub(crate) use needs::Need;

/// Which side of the window is the longer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    Portrait,
    Landscape,
}

/// An event to look for. Fields left out match anything.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Pattern {
    /// The gesture began, or the part of it that a `during` looks at.
    Start,
    /// Marked text (not empty) was set and accepted.
    Marked {
        #[serde(default)]
        field: Option<Field>,
        #[serde(default)]
        contains: Option<String>,
        /// UIKit handed it over, whether yebisu took it or not: as a condition
        /// it must not depend on yebisu.
        #[serde(default)]
        refused_too: bool,
        /// It came to a text client that had been replaced, or to none such.
        #[serde(default)]
        retired: Option<bool>,
        /// It begins here in its field, in UTF-16.
        #[serde(default)]
        at: Option<usize>,
    },
    /// Marked text was confirmed and accepted.
    Committed {
        #[serde(default)]
        field: Option<Field>,
        #[serde(default)]
        via: Option<Via>,
        #[serde(default)]
        refused_too: bool,
        /// As for `marked`; the text need not have been marked then.
        #[serde(default)]
        retired: Option<bool>,
    },
    Discarded {
        #[serde(default)]
        field: Option<Field>,
    },
    Key {
        chord: String,
        #[serde(default)]
        phase: Option<KeyPhase>,
        #[serde(default)]
        origin: Option<Origin>,
        /// The yebisu command it must have run.
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        usage: Option<u16>,
        #[serde(default)]
        characters: Option<String>,
    },
    /// Any key from this origin: a press, or `phase`. While marked text is
    /// open only the `up` shows (see [`Event::Key`]).
    AnyKey {
        origin: Origin,
        #[serde(default)]
        phase: Option<KeyPhase>,
    },
    /// A practice host received input (text, key, paste, image).
    AnyInput,
    /// A practice host received input in this pane (`h1/p2`), as this text in
    /// one piece, with these bytes (hex), over this connection of the host.
    Received {
        #[serde(default)]
        at: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        bytes: Option<String>,
        #[serde(default)]
        link: Option<u64>,
    },
    /// A practice host received a key event.
    KeyReceived {
        #[serde(default)]
        chord: Option<String>,
        #[serde(default)]
        phase: Option<KeyPhase>,
    },
    /// A paste of exactly this text reached a host.
    Pasted {
        #[serde(default)]
        text: Option<String>,
    },
    ImagePasted,
    Request {
        method: String,
        #[serde(default)]
        target: Option<String>,
        #[serde(default)]
        host: Option<String>,
        /// Each of these arguments had this value; others do not matter.
        #[serde(default)]
        args: Map<String, Value>,
    },
    /// Any request.
    AnyRequest,
    /// The practice host did this on cue.
    Host {
        did: String,
        #[serde(default)]
        host: Option<String>,
    },
    Focus {
        field: Field,
        #[serde(default)]
        takes_text: Option<bool>,
        #[serde(default)]
        responder: Option<String>,
    },
    Screen {
        key: String,
        #[serde(default)]
        value: Option<Value>,
    },
    Keyboard {
        #[serde(default)]
        placement: Option<Placement>,
        #[serde(default)]
        hardware: Option<bool>,
        #[serde(default)]
        language: Option<String>,
    },
    /// The window changed between portrait and landscape.
    Rotated,
    /// The window turned to this orientation from the other one.
    Turned {
        to: Orientation,
    },
    /// The window's size changed at all.
    Resized,
    /// The window became narrower than this many points.
    NarrowerThan {
        points: f32,
    },
    Lifecycle {
        phase: Phase,
    },
    Link {
        state: LinkState,
        #[serde(default)]
        host: Option<String>,
    },
    /// The app was started again.
    Relaunched,
    /// A range of cells was selected.
    Selected,
    Deselected,
    /// The pasteboard took a text of the session (or any change).
    Copied {
        #[serde(default)]
        text: Option<String>,
        /// yebisu wrote it, or another app did.
        #[serde(default)]
        own: Option<bool>,
    },
    /// The menu opened; with `picked` or `ended` it closed in that way.
    Menu {
        name: String,
        #[serde(default)]
        picked: Option<String>,
        #[serde(default)]
        ended: Option<String>,
    },
    /// A contact with the app. The session's card and a pointer that only
    /// hovers count when they are asked for.
    Touched {
        #[serde(default)]
        pointer: Option<Pointer>,
        #[serde(default)]
        phase: Option<TouchPhase>,
        /// It lay on this part, where it was painted last and could be seen:
        /// a part of `drawn`, `terminal`, `pane:ID` or `card`. With `ended_on`
        /// it began there.
        #[serde(default)]
        on: Option<String>,
        /// The contact ended on this part.
        #[serde(default)]
        ended_on: Option<String>,
        #[serde(default)]
        button: Option<Button>,
    },
    Answered {
        question: String,
    },
    /// The part was painted so that it can be seen: inside its clip and under
    /// no other layer. A `*` at the end of `part` stands for any ending.
    Drawn {
        part: String,
        #[serde(default)]
        field: Option<Field>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        contains: Option<String>,
        #[serde(default)]
        on: Option<bool>,
        /// It is painted no more, or can be seen no more.
        #[serde(default)]
        gone: bool,
    },
    /// A terminal surface was painted.
    Frame {
        #[serde(default)]
        host: Option<String>,
        #[serde(default)]
        kept: Option<bool>,
        /// This marker line is readable on it.
        #[serde(default)]
        mark: Option<String>,
        /// It is from the link generation the host has now.
        #[serde(default)]
        current: Option<bool>,
    },
    Scrolled {
        #[serde(default)]
        by: Option<By>,
        #[serde(default)]
        host: Option<String>,
    },
    Opened {
        #[serde(default)]
        to: Option<Opening>,
        #[serde(default)]
        address: Option<String>,
        #[serde(default)]
        accepted: Option<bool>,
    },
    PasteboardRead {
        #[serde(default)]
        by: Option<String>,
        /// It held what the session had put there, or something else.
        #[serde(default)]
        own: Option<bool>,
    },
    Log {
        code: String,
    },
    Picture {
        #[serde(default)]
        by: Option<By>,
        /// This part was painted at that moment.
        #[serde(default)]
        part: Option<String>,
    },
    /// Any of these.
    AnyOf {
        of: Vec<Pattern>,
    },
    /// Every `then` that came after the first `first`.
    After {
        first: Box<Pattern>,
        then: Box<Pattern>,
    },
    /// Every `to` that came this many milliseconds after the last `from` before
    /// it: how long a key or a finger was down, a trip away took, nothing was
    /// touched. Between two lifecycle events the wall clock counts.
    Lasted {
        from: Box<Pattern>,
        to: Box<Pattern>,
        #[serde(default)]
        at_least: Option<u64>,
        #[serde(default)]
        at_most: Option<u64>,
    },
}

impl Pattern {
    /// Whether it is there as soon as the gesture is on the screen, so it
    /// shows nothing that anybody did.
    pub(crate) fn is_start(&self) -> bool {
        match self {
            Self::Start => true,
            Self::AnyOf { of } => of.iter().any(Self::is_start),
            _ => false,
        }
    }
}

/// The events `pattern` matches. Patterns about a change (`Rotated`) compare
/// with the last value, which may come from before the gesture.
pub(super) fn hits(seen: &Seen<'_>, pattern: &Pattern) -> Vec<usize> {
    hits_after(seen, pattern, None)
}

/// The same behind the event at `from`, so nested `After` read as a sequence.
fn hits_after(seen: &Seen<'_>, pattern: &Pattern, from: Option<usize>) -> Vec<usize> {
    match pattern {
        Pattern::AnyOf { of } => {
            let mut all: Vec<usize> = of
                .iter()
                .flat_map(|one| hits_after(seen, one, from))
                .collect();
            all.sort_unstable();
            all.dedup();
            all
        }
        Pattern::After { first, then } => hits_after(seen, first, from)
            .first()
            .map(|first| hits_after(seen, then, Some(*first)))
            .unwrap_or_default(),
        // A part has no event of its own for that.
        Pattern::Start if seen.is_part() => (from.is_none() && !seen.events.is_empty())
            .then_some(0)
            .into_iter()
            .collect(),
        _ => {
            let mut found = match pattern {
                Pattern::Touched { .. } => touched::hits(seen, pattern),
                Pattern::Lasted {
                    from,
                    to,
                    at_least,
                    at_most,
                } => elapsed::hits(seen, from, to, *at_least, *at_most),
                Pattern::Frame { current, .. } => plain::frames(seen, pattern, *current),
                _ => matches(seen, pattern),
            };
            found.retain(|hit| from.is_none_or(|from| *hit > from));
            found
        }
    }
}

fn matches(seen: &Seen<'_>, pattern: &Pattern) -> Vec<usize> {
    let mut size = seen
        .before
        .iter()
        .rev()
        .find_map(|event| match event.event {
            Event::Geometry { width, height, .. } => Some((width, height)),
            _ => None,
        });
    let mut launched = seen
        .before
        .iter()
        .any(|event| matches!(event.event, Event::Launch { .. }));
    let mut found = Vec::new();
    for (index, stamped) in seen.events.iter().enumerate() {
        let event = &stamped.event;
        let hit = match (pattern, event) {
            (
                Pattern::Rotated
                | Pattern::Turned { .. }
                | Pattern::Resized
                | Pattern::NarrowerThan { .. },
                Event::Geometry { width, height, .. },
            ) => {
                let old = size.replace((*width, *height));
                old.is_some_and(|(w, h)| match pattern {
                    Pattern::Rotated => (w > h) != (width > height),
                    Pattern::Turned { to } => {
                        (w > h) != (width > height)
                            && (width > height) == (*to == Orientation::Landscape)
                    }
                    Pattern::NarrowerThan { points } => w >= *points && width < points,
                    _ => (w, h) != (*width, *height),
                })
            }
            (Pattern::Relaunched, Event::Launch { .. }) => std::mem::replace(&mut launched, true),
            _ => plain::is(pattern, event, seen.is_guessing()),
        };
        if hit {
            found.push(index);
        }
    }
    found
}

/// A pattern or a fact in a message, as the catalog writes it without what was
/// left out.
pub(crate) fn words(named: &impl Serialize) -> String {
    fn short(value: Value) -> Value {
        match value {
            Value::Object(parts) => parts
                .into_iter()
                .filter(|(_, part)| !matches!(part, Value::Null | Value::Bool(false)))
                .filter(|(_, part)| part.as_object().is_none_or(|part| !part.is_empty()))
                .map(|(name, part)| (name, short(part)))
                .collect::<Map<_, _>>()
                .into(),
            Value::Array(parts) => parts.into_iter().map(short).collect(),
            value => value,
        }
    }
    serde_json::to_value(named).map_or_else(|_| "?".to_owned(), |value| short(value).to_string())
}
