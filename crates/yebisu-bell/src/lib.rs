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
//! - `link`: the same origin interface over the network, for other hosts;
//! - [`record`]: the host record, written by one thread for every task;
//! - [`config`], [`paths`], [`random`]: the owner's settings, the private state
//!   directory and this host's identity, and fresh identifiers.

pub mod changes;
pub mod apns;
pub mod clock;
pub mod config;
mod error;
pub mod herdr;
pub mod addresses;
pub mod auth;
pub mod devices;
pub mod http;
pub mod hub;
pub mod origin;
pub mod paths;
pub mod random;
pub mod record;
pub mod push;
pub mod source;
pub mod terminals;
pub mod tls;

pub use error::{Error, Result};
