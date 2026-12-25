//! Black-box trials of `yebisu-bell`: it starts the real program and pretends
//! to be the agents, the devices, Apple and an attacker, then compares what
//! everybody saw. See the crate's README for its use and its assumptions.

// keep-sorted start
pub mod agent;
pub mod apns;
pub mod apple;
pub mod attack;
pub mod blocking;
pub mod book;
pub mod cases;
pub mod client;
pub mod content;
pub mod device;
pub mod directory;
pub mod error;
pub mod events;
pub mod evidence;
pub mod generate;
pub mod linked;
pub mod mutants;
pub mod oracle;
pub mod pairing;
pub mod press;
pub mod profile;
pub mod program;
pub mod prompts;
pub mod record;
pub mod report;
pub mod rng;
pub mod schedule;
pub mod steps;
pub mod text;
pub mod transcript;
pub mod trial;
pub mod turns;
pub mod way;
pub mod wire;
pub mod world;
// keep-sorted end

pub use error::{Error, Result};
