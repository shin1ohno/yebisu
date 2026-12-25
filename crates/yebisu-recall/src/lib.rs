//! Recordings of terminals and everything computed from them, shared by the
//! host's recorder, the iPad and the public web page. No sockets, no threads,
//! no clock, no GPUI. The contract is docs/night-replay.md.
//!
//! Bottom up:
//! - [`codec`]: bounded reading of untrusted bytes;
//! - [`model`]: terminals, moments and events;
//! - [`event_code`]: events as bytes;
//! - [`segment`]: a stretch of one terminal as a file;
//! - [`sealed`]: files encrypted in blocks that can be read alone;
//! - [`screen`]: the emulator, and its state as a drawing;
//! - [`replay`]: any moment of a recording, forwards at any speed;
//! - [`tap`]: every row before it is destroyed;
//! - [`extract`]: the lines a person saw, once;
//! - [`normal`]: text as search compares it;
//! - [`index`]: substring search over a year of lines;
//! - [`report`]: one night in one minute, with evidence;
//! - [`sync`]: what the iPad and the host say to each other.

pub mod codec;
mod error;
pub mod event_code;
pub mod extract;
pub mod index;
pub mod model;
pub mod normal;
pub mod replay;
pub mod report;
pub mod screen;
#[cfg(feature = "seal")]
pub mod sealed;
pub mod segment;
pub mod sync;
pub mod tap;

pub use error::{Error, Result};
