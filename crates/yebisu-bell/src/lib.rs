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
//! - [`push`]: decides what each device is told, in which order, and records it;
//!   [`apns`] carries it to Apple;
//! - `hub`: devices, pushes and the phone-facing server;
//! - `link`: the same origin interface over the network, for other hosts.

pub mod apns;
pub mod clock;
mod error;
pub mod origin;
pub mod push;
pub mod source;

pub use error::{Error, Result};
