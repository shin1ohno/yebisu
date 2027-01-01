//! Input and the terminal it is typed for, for both kinds of Herdr: the
//! terminal's name (`Target`), what a connection can be sent to (`Reach`),
//! the switch the person asked for (`Switch`), what the input core is told
//! about the shown terminal (`dest`) and the way to the wire (`send`). The
//! contract is docs/input-core.md.
mod dest;
mod reach;
pub(crate) mod refused;
mod send;
mod switch;

pub(crate) use dest::{Drawn, Shown, dest, place};
pub(crate) use reach::Reach;
pub(crate) use refused::Refusals;
pub(crate) use send::{Backlog, QUEUE, Turn, typed, why};
pub(crate) use switch::{Switch, Until};

use crate::{terminal::InputTarget, terminal_input::Destination};

/// The terminal a key or a text is typed for. Equality is identity: a pane
/// beside it that ends, a zoom, a layout change or a new revision leaves it
/// the same place; another connection, boot, pane or popup is another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    /// `Link::generation`: one connection of one host, never used again.
    pub generation: u64,
    pub boot: String,
    pub target: InputTarget,
}

impl From<&Destination> for Target {
    fn from(destination: &Destination) -> Self {
        destination.clone().into()
    }
}
impl From<Destination> for Target {
    fn from(destination: Destination) -> Self {
        Self {
            generation: destination.generation,
            boot: destination.boot,
            target: destination.target,
        }
    }
}

#[cfg(test)]
#[path = "input_target/tests.rs"]
mod tests;
