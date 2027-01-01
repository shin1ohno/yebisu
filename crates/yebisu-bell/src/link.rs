//! Other hosts (docs/bell-contract.md, "Hub and satellites"). A satellite dials
//! its hub, and the hub then has one more [`OriginHandle`]; nothing behind it
//! knows that this one has a network in it.
//!
//! What crosses the link is one HTTP upgrade and then frames: four bytes of
//! length and that much JSON. Both ends are this program, so a WebSocket would
//! only add its own framing, its own limits and two crates.
//!
//! - `code`: what `yebisu-bell link new` shows and `join` takes;
//! - `wire`, `frames`: what is said, and how it is cut into frames;
//! - the hub: `book` (which hosts are linked), `door` (who comes in), `far` (one
//!   connection), `lane` (answers that outlive a connection), `held` (who has
//!   confirmed the list of devices), `notes` (lines of satellites for the hub's
//!   record);
//! - the satellite: `dial` (to the pinned hub), `membership` (its hub, and the
//!   devices it trusts), `mirror` (its state for the next snapshot), `satellite`
//!   (dials again and again), `session` (one connection);
//! - `transit`: how old a message is, on two clocks that never agree.
//!
//! [`OriginHandle`]: crate::origin::OriginHandle

mod book;
mod code;
mod dial;
mod door;
mod far;
mod frames;
mod held;
mod lane;
mod mdns;
mod membership;
mod mirror;
mod notes;
mod pinned;
mod satellite;
mod session;
mod transit;
mod wire;

pub use book::{Linked, Satellite};
pub use code::JoinCode;
pub use membership::{HubDevice, Joined};
pub use satellite::HubLink;

pub(crate) use book::{Book, CODE_LIFETIME};
pub(crate) use dial::target;
pub(crate) use door::{Door, DoorParts};
pub(crate) use held::MOMENT;
pub(crate) use membership::Membership;
pub(crate) use satellite::{Link, Local};
pub(crate) use wire::Why;

use std::time::Duration;

/// Either end speaks at least this often.
const ALIVE: Duration = Duration::from_secs(4);
/// When nothing at all was heard for so long, the link is dead. With the time
/// to notice it, a dead link is known within 15 seconds.
const SILENCE: Duration = Duration::from_secs(12);
/// A message of the hub that was on its way for longer ends the link: whoever
/// pressed a button then has already been told something else.
const STALE: Duration = Duration::from_secs(6);
/// How long after a press its answer is sent once more over a new connection,
/// to learn what became of it. With [`STALE`] it stays below the time a phone
/// waits.
const AGAIN: Duration = Duration::from_secs(6);
/// To say who one is.
const GREETING: Duration = Duration::from_secs(5);

/// Why a link does not work. No message has anything of a question in it.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("this is not a join code; `yebisu-bell link new` on the hub shows one")]
    Code,
    #[error("the working tree on that host could not be read")]
    FarChanges,
    #[error("the terminal server of that host did not do what was asked")]
    FarTerminal,
    #[error("the connection to the other host is gone")]
    Gone,
    #[error("the other host broke the rules of the link: {0}")]
    Protocol(&'static str),
    #[error("the hub refused: {0}")]
    Refused(Why),
    #[error("no address of the hub answers, or what answers there is not this hub")]
    Unreachable,
    // keep-sorted end
}

pub(crate) type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
