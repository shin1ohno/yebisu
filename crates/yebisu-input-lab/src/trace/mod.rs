//! Plays a trace from a device and says whether every letter arrived.
//!
//! [`play`] makes the recorded calls into a fresh core, with letters that
//! are made up; [`judge`] watches the places the letters were pressed in,
//! and knows nothing of the core but what comes out of it. [`runs`] records
//! runs of the lab itself, to try both.
mod alphabet;
pub mod judge;
pub mod play;
pub mod runs;
mod stage;

pub use judge::{Fault, Wrong};
pub use play::{Player, Report, play};
pub use stage::{Spot, Term};
