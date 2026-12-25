//! herdr-core as an observer sees it: which sessions run, the framed protocol,
//! what a paint looks like, and the private counter that audits a recording.
//!
//! Nothing here starts a core, locks its files or sends a terminal anything.

pub(crate) mod connection;
pub(crate) mod discover;
pub mod frame;
pub(crate) mod hearing;
pub(crate) mod link;
pub mod paint;
pub(crate) mod queue;
pub(crate) mod tty;
pub mod wire;
