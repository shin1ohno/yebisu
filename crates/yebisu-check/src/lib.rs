//! The guided device session without its screen: what is recorded
//! ([`event`]), what counts as proof ([`checks`]), what the owner is asked to
//! do ([`catalog`]), how a session advances ([`session`]) and what it leaves
//! behind ([`result`]).
//!
//! Nothing here reads a clock, a file, the network or a view. The app, the
//! host tests and the browser page feed the same events in and get the same
//! verdicts out, so a failure recorded on an iPad can be judged again anywhere.
//! docs/device-session.md states the rules these types enforce.

pub mod catalog;
pub mod checks;
mod claim;
mod error;
pub mod event;
pub mod result;
pub mod review;
pub mod session;

pub use error::{Error, Result};
