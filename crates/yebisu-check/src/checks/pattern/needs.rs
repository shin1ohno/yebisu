//! What a condition rests on. A condition is for the hand, iPadOS or a practice
//! host: one that yebisu can spoil would turn yebisu's fault into "not
//! observed", unless another claim of the gesture notices that fault.
use super::Pattern;
use crate::{
    checks::{Fact, facts::is_option},
    event::Origin,
};
use serde_json::Value;

/// Something yebisu has to bring about before a condition can come true.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Need {
    Happens(Pattern),
    Painted(String),
    Holds(Fact, Option<Value>),
}

/// Whether yebisu has to paint the part before a hand can be on it. A practice host
/// prints what `text:` names.
fn is_painted(part: &&String) -> bool {
    !["terminal", "card"].contains(&part.as_str())
        && !part.starts_with("pane:")
        && !part.starts_with("text:")
}

impl Pattern {
    /// What of it depends on yebisu; empty for what only the hand, iPadOS or
    /// the practice host does.
    pub(crate) fn needs(&self) -> Vec<Need> {
        let own = || vec![Need::Happens(self.clone())];
        match self {
            Self::AnyOf { of } => of.iter().flat_map(Self::needs).collect(),
            Self::After { first, then } => [first.needs(), then.needs()].concat(),
            Self::Lasted { from, to, .. } => [from.needs(), to.needs()].concat(),
            Self::Nth { of, .. } | Self::Twice { of, .. } => of.needs(),
            Self::Start
            | Self::Rotated
            | Self::Turned { .. }
            | Self::Resized
            | Self::NarrowerThan { .. }
            | Self::Lifecycle { .. }
            | Self::Relaunched
            | Self::Reopened
            | Self::Modifiers { .. }
            // The card asks, and only the hand ends a round.
            | Self::Round { .. }
            | Self::Keyboard { .. }
            | Self::Answered { .. }
            | Self::AnyKey {
                origin: Origin::Hardware,
                ..
            }
            | Self::Key {
                origin: Some(Origin::Hardware),
                command: None,
                ..
            }
            // Handed over by UIKit, whatever yebisu does with it.
            | Self::Marked {
                refused_too: true, ..
            }
            | Self::Committed {
                refused_too: true, ..
            }
            // iPadOS closed its own menu, or another app copied.
            | Self::Menu { ended: Some(_), picked: None, .. }
            | Self::Copied {
                own: Some(false), ..
            }
            | Self::Picture {
                by: Some(crate::event::By::System),
                part: None,
            } => Vec::new(),
            // A host answers or refuses only what yebisu asked.
            Self::Host { did, host } => did
                .strip_prefix("answered ")
                .or_else(|| did.strip_prefix("refused "))
                .map(|method| {
                    Need::Happens(Self::Request {
                        method: method.to_owned(),
                        target: None,
                        host: host.clone(),
                        args: serde_json::Map::new(),
                    })
                })
                .into_iter()
                .collect(),
            // Nobody can touch what was never painted.
            Self::Touched { on, ended_on, .. } => on
                .iter()
                .chain(ended_on)
                .filter(is_painted)
                .map(|part| Need::Painted(part.clone()))
                .collect(),
            Self::Dragged { on, .. } => on
                .iter()
                .filter(is_painted)
                .map(|part| Need::Painted(part.clone()))
                .collect(),
            Self::Screen { key, .. } if is_option(key) => Vec::new(),
            _ => own(),
        }
    }

    /// Whether only the hand, iPadOS or the practice host can bring it.
    pub(crate) fn is_outside(&self) -> bool {
        self.needs().is_empty()
    }
}
