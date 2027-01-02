//! `yebisu-bell`, the program on the owner's hosts. It is separate from Herdr
//! and from the yebisu app, and an agent behaves as if it were not installed
//! whenever it is stopped (docs/bell.md, docs/bell-contract.md).
//!
//! One process, a few tasks, each the only owner of its state:
//!
//! ```text
//! source::* ──SourceEvent──▶ origin ──OriginEvent──▶ hub ──▶ apns, http
//!     ▲                        ▲                      │
//!     └──────── HandOff ───────┘◀────OriginRequest────┘
//! ```
//!
//! - [`source`]: finds waiting agents and hands answers to them;
//! - [`origin`]: owns the desk of this host's questions and its record;
//! - [`herdr`]: the terminal servers of this host; [`terminals`]: an agent's
//!   screen and keys; [`changes`]: what an agent changed in its folder;
//! - [`push`]: decides what each device is told, in which order, and records it;
//!   [`apns`] carries it to Apple;
//! - `hub`: devices, pushes and the phone-facing server;
//! - [`serve`]: starts all of this in order and ends it; [`control`]: how the
//!   commands reach it; [`cli`], [`service`], [`hooks_install`]: the commands;
//! - [`link`]: the same origin interface over the network, for other hosts;
//! - [`record`]: the host record, written by one thread for every task;
//! - [`config`], [`paths`], [`random`]: the owner's settings, the private state
//!   directory and this host's identity, and fresh identifiers.

pub mod addresses;
pub mod apns;
pub mod auth;
pub mod changes;
pub mod cli;
pub mod clock;
pub mod config;
pub mod control;
mod descriptors;
pub mod devices;
mod error;
pub mod herdr;
pub mod hook;
pub mod hooks_install;
pub mod http;
pub mod hub;
mod joints;
pub mod link;
pub mod origin;
pub mod paths;
pub mod push;
pub mod random;
pub mod record;
pub mod serve;
pub mod service;
pub mod source;
pub mod terminals;
#[cfg(test)]
mod testing;
pub mod tls;

pub use error::{Error, Result};
pub use joints::HostTerminals;

/// The agent's name on a notice of this program itself.
pub(crate) const OWN_NOTICE: &str = "yebisu-bell";

/// What this build calls itself. A release is told its full version, which ends
/// in the number of its build (scripts/bell/release.py), so that a host's record
/// and `status` tell two builds of one source version apart.
pub const VERSION: &str = match option_env!("YEBISU_BELL_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
