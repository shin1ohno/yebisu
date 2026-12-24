//! Patterns name an event in the catalog.
use super::Seen;
use crate::event::{
    Event, Field, KeyPhase, LinkState, Origin, Phase, Placement, Pointer, Received, TouchPhase,
    base, chord,
};
use serde::{Deserialize, Serialize};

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
    /// The gesture began.
    Start,
    /// Marked text (not empty) was set and accepted.
    Marked {
        #[serde(default)]
        field: Option<Field>,
        #[serde(default)]
        contains: Option<String>,
    },
    /// Marked text was confirmed and accepted.
    Committed {
        #[serde(default)]
        field: Option<Field>,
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
    },
    /// Any request.
    AnyRequest,
    /// The practice host did this on cue.
    Host {
        did: String,
    },
    Focus {
        field: Field,
    },
    Screen {
        key: String,
        #[serde(default)]
        value: Option<serde_json::Value>,
    },
    Keyboard {
        #[serde(default)]
        placement: Option<Placement>,
        #[serde(default)]
        hardware: Option<bool>,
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
    },
    Menu {
        name: String,
    },
    Touched {
        pointer: Pointer,
        #[serde(default)]
        phase: Option<TouchPhase>,
    },
    Answered {
        question: String,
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

/// A pattern about a key-up means the key, whatever modifiers are still held.
fn same_key(wanted: &str, phase: Option<KeyPhase>, found: &str) -> bool {
    let (wanted, found) = (chord(wanted), chord(found));
    wanted == found || (phase == Some(KeyPhase::Up) && base(&wanted) == base(&found))
}

fn is<T: PartialEq>(wanted: Option<&T>, found: &T) -> bool {
    wanted.is_none_or(|wanted| wanted == found)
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
        _ => {
            let mut found = matches(seen, pattern);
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
            _ => plain(pattern, event),
        };
        if hit {
            found.push(index);
        }
    }
    found
}

fn plain(pattern: &Pattern, event: &Event) -> bool {
    match (pattern, event) {
        (Pattern::Start, Event::Gesture { .. })
        | (Pattern::AnyInput, Event::Received { .. })
        | (Pattern::AnyRequest, Event::Request { .. }) => true,
        (
            Pattern::Marked { field, contains },
            Event::Mark {
                field: at,
                text,
                accepted: true,
                ..
            },
        ) => {
            !text.is_empty()
                && is(field.as_ref(), at)
                && contains.as_ref().is_none_or(|part| text.contains(part))
        }
        (
            Pattern::Committed { field },
            Event::Commit {
                field: at,
                text,
                composing: true,
                accepted: true,
            },
        ) => !text.is_empty() && is(field.as_ref(), at),
        (Pattern::Discarded { field }, Event::Discard { field: at, .. }) => is(field.as_ref(), at),
        (
            Pattern::Key {
                chord,
                phase,
                origin,
                command,
            },
            Event::Key {
                phase: now,
                chord: pressed,
                origin: from,
                outcome,
            },
        ) => {
            same_key(chord, *phase, pressed)
                && is(phase.as_ref(), now)
                && is(origin.as_ref(), from)
                && command.as_ref().is_none_or(
                    |name| matches!(outcome, crate::event::Outcome::Command(ran) if ran == name),
                )
        }
        (
            Pattern::AnyKey { origin, phase },
            Event::Key {
                phase: now,
                origin: from,
                ..
            },
        ) => origin == from && phase.unwrap_or(KeyPhase::Down) == *now,
        (
            Pattern::KeyReceived { chord, phase },
            Event::Received {
                what:
                    Received::Key {
                        chord: pressed,
                        phase: now,
                    },
                ..
            },
        ) => {
            chord
                .as_ref()
                .is_none_or(|chord| same_key(chord, *phase, pressed))
                && is(phase.as_ref(), now)
        }
        (Pattern::Pasted { text }, Event::Received { what, .. }) => {
            matches!(what, Received::Paste(got) if is(text.as_ref(), got))
        }
        (Pattern::ImagePasted, Event::Received { what, .. }) => {
            matches!(what, Received::Image { .. })
        }
        (
            Pattern::Request { method, target },
            Event::Request {
                method: called,
                target: on,
                ..
            },
        ) => method == called && (target.is_none() || target == on),
        (Pattern::Host { did }, Event::Host { did: done, .. }) => did == done,
        (Pattern::Focus { field }, Event::Focus { field: now, .. }) => field == now,
        (
            Pattern::Screen { key, value },
            Event::Screen {
                key: at,
                value: now,
            },
        ) => key == at && is(value.as_ref(), now),
        (
            Pattern::Keyboard {
                placement,
                hardware,
            },
            Event::Keyboard {
                placement: now,
                hardware: attached,
                ..
            },
        ) => is(placement.as_ref(), now) && is(hardware.as_ref(), attached),
        (Pattern::Lifecycle { phase }, Event::Lifecycle { phase: now }) => phase == now,
        (
            Pattern::Link { state, host },
            Event::Link {
                state: now,
                host: at,
                ..
            },
        ) => state == now && is(host.as_ref(), at),
        (Pattern::Selected, Event::Selection { text, range }) => text.is_some() && *range,
        (Pattern::Deselected, Event::Selection { text, .. }) => text.is_none(),
        (Pattern::Copied { text }, Event::Clipboard { text: now, .. }) => {
            text.is_none() || text == now
        }
        (
            Pattern::Menu { name },
            Event::Menu {
                name: opened,
                items,
            },
        ) => name == opened && !items.is_empty(),
        (
            Pattern::Touched { pointer, phase },
            Event::Touch {
                pointer: by,
                phase: now,
                ..
            },
        ) => pointer == by && is(phase.as_ref(), now),
        (Pattern::Answered { question }, Event::Answer { question: to, .. }) => question == to,
        _ => false,
    }
}
