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
//! - [`ask`]: what an agent adapter hands over; [`fleet`]: what all agents do;
//! - [`agent`]: the adapters of single agents;
//! - [`policy`]: what an answer must prove, by what it allows;
//! - [`record`]: the lines of the host record.

pub mod agent;
pub mod answer;
pub mod ask;
pub mod card;
pub mod desk;
mod error;
pub mod fleet;
pub mod framed;
pub mod id;
pub mod policy;
pub mod record;
pub mod seal;
pub mod text;
pub mod trust;

pub use error::{Error, Result};
