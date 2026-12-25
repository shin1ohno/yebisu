//! What `yebisu-bell` decides, free of IO: no clock, no random source, no
//! socket and no file. The host program, the test page (WebAssembly) and the
//! unit tests run this same code. The contract is docs/bell-contract.md.
//!
//! Bottom up:
//! - [`id`]: identifiers and their hex form;
//! - [`framed`]: the one way bytes are laid out before hashing or signing;
//! - [`text`]: untrusted text made safe to show, and cut to size;
//! - [`trust`]: trust levels, device keys and signatures;
//! - [`card`]: the question as every device shows it, and its digest;
//! - [`answer`]: the signed answer envelope;
//! - [`desk`]: every question of one origin, and the only place that accepts an answer;
//! - [`seal`]: bytes only one device can open;
//! - [`notice`]: complete pushes for one device; [`receipt`]: what it did with them;
//! - [`session`]: what a device or a satellite signs to prove who it is;
//! - [`endorse`]: what a device signs to vouch for another one;
//! - [`ask`]: what an agent adapter hands over; [`fleet`]: what all agents do;
//! - [`agent`]: the adapters of single agents;
//! - [`policy`]: what an answer must prove, by what it allows;
//! - [`record`]: the lines of the host record;
//! - [`report`]: compares those lines with what the devices received.

pub mod agent;
pub mod answer;
pub mod ask;
pub mod card;
pub mod desk;
pub mod endorse;
mod error;
pub mod fleet;
pub mod framed;
pub mod id;
pub mod notice;
pub mod policy;
pub mod receipt;
pub mod record;
pub mod report;
pub mod seal;
pub mod session;
pub mod text;
pub mod trust;

pub use error::{Error, Result};

/// Bytes of one JSON body of the phone-facing API. No longer card, answer or
/// batch of receipts is parsed.
pub const MAX_JSON: usize = 64 * 1024;
