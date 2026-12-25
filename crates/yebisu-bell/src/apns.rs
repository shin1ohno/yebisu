//! Sends pushes to Apple with the owner's own key, straight from the hub.
//!
//! Credentials, the ES256 provider token and device tokens come from the pinned
//! fork's `sheprd-apns`. Its sender is not used: it has no expiry and no push
//! identifier, it keeps a dead connection, and it cannot be pointed at a test
//! server. [`Sender`] is a changed copy that has all of these.
//!
//! One [`Sender::attempt`] is one request with its own short limit. Until it has
//! left this host it can be called back. Whether to try again is decided by
//! [`crate::push`], which knows if the question is still open.

mod connect;
mod lane;
mod push;
mod reply;
mod send;

pub(crate) use connect::race;
pub use connect::{Endpoint, Timing};
pub use push::{MAX_COLLAPSE_ID, MAX_PAYLOAD, Priority, Push, PushType};
pub use reply::{Cause, Reply, Verdict};
pub use send::Sender;
pub use sheprd_apns::{Config, DeviceToken, Host};
