//! What kind of event one is for the session: a cause, an effect, or a fact
//! that lasts.
use super::{By, Event, KeyPhase, Over, Received, Rect, TouchPhase};

impl Event {
    /// It cannot change what a hand did, so a gesture may close although it
    /// keeps coming. `Scrolled` is not among them: the rest of a coast must not
    /// count for the next gesture.
    pub(crate) fn is_passive(&self) -> bool {
        matches!(
            self,
            Self::Gesture { .. }
                | Self::Candidate { .. }
                | Self::Screen { .. }
                | Self::Stall { .. }
                | Self::Drawn { .. }
                | Self::Frame { .. }
                | Self::Log { .. }
                | Self::Header(_)
                | Self::Hello { .. }
                | Self::NothingHappened
                | Self::Round { .. }
        ) || self.is_off_the_app()
    }

    /// A contact with the session's card, or a pointer that only moved.
    pub(crate) fn is_off_the_app(&self) -> bool {
        matches!(
            self,
            Self::Touch {
                on: Some(Over::Card),
                ..
            } | Self::Touch {
                phase: TouchPhase::Hover,
                ..
            }
        )
    }

    /// Where a painted part can be seen, when it can: inside its clip and under
    /// no other layer.
    pub(crate) fn visible(&self) -> Option<Rect> {
        match self {
            Self::Drawn {
                rect,
                covered: false,
                ..
            } => rect.filter(|rect| !rect.is_empty()),
            _ => None,
        }
    }

    /// A call of a text client that had been replaced, which yebisu refused as
    /// it has to. It changes nothing.
    pub(crate) fn is_refused_leftover(&self) -> bool {
        matches!(
            self,
            Self::Mark {
                accepted: false,
                retired: true,
                ..
            } | Self::Commit {
                accepted: false,
                retired: true,
                ..
            }
        )
    }

    /// What input has to come from: a host receives nothing by itself.
    pub(crate) fn causes_input(&self) -> bool {
        match self {
            Self::Key { phase, .. } => *phase != KeyPhase::Up,
            Self::Mark { .. } | Self::Commit { .. } => !self.is_refused_leftover(),
            Self::Menu { .. } => true,
            Self::Touch { .. } => !self.is_off_the_app(),
            _ => false,
        }
    }

    /// What a hand sends. A terminal answers queries in raw bytes by itself,
    /// and a release belongs to a key that was pressed before.
    pub(crate) fn is_input(&self) -> bool {
        match self {
            Self::Received { what, .. } => match what {
                Received::Text(_) | Received::Paste(_) | Received::Image { .. } => true,
                Received::Key { phase, .. } => *phase != KeyPhase::Up,
                Received::Raw(_) => false,
            },
            _ => false,
        }
    }

    /// The lasting fact it tells, if it tells one: the last event of each is
    /// the state the next gesture starts from.
    pub(crate) fn fact_key(&self) -> Option<String> {
        if self.is_refused_leftover() {
            return None;
        }
        Some(match self {
            Self::Geometry { .. } => "geometry".into(),
            Self::Focus { .. } => "focus".into(),
            Self::Keyboard { .. } => "keyboard".into(),
            Self::Lifecycle { .. } => "lifecycle".into(),
            Self::Launch { .. } => "launch".into(),
            Self::Reopened => "reopened".into(),
            Self::Modifiers { .. } => "modifiers".into(),
            Self::Selection { .. } => "selection".into(),
            Self::Clipboard { .. } => "clipboard".into(),
            Self::Link { host, .. } => format!("link {host}"),
            Self::Hello { host, .. } => format!("hello {host}"),
            Self::Screen { key, .. } => format!("screen {key}"),
            Self::Mark { field, .. } | Self::Commit { field, .. } | Self::Discard { field, .. } => {
                format!("composition {field:?}")
            }
            Self::Menu { name, .. } => format!("menu {name}"),
            Self::Frame { .. } => "frame".into(),
            Self::Drawn { part, field, .. } => match field {
                Some(field) => format!("drawn {part} in {field:?}"),
                None => format!("drawn {part}"),
            },
            Self::Scrolled {
                at, by: By::App, ..
            } => format!("top {at}"),
            // The count of a host's connections and the size it was told. An
            // `attach` may tell both, and a later size must not hide the count.
            Self::Request { host, args, .. } if args.contains_key("link") => {
                format!("connection {host}")
            }
            Self::Request { host, args, .. }
                if args.contains_key("columns") && args.contains_key("rows") =>
            {
                format!("size {host}")
            }
            // A text to be selected is printed before the owner's turn.
            Self::Host {
                host,
                spot: Some(spot),
                ..
            } => format!("block {host}/{}", spot.pane),
            _ => return None,
        })
    }
}
