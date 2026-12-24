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
//! - `hub`: devices, pushes and the phone-facing server;
//! - `link`: the same origin interface over the network, for other hosts.

pub mod addresses;
pub mod auth;
pub mod clock;
pub mod devices;
mod error;
pub mod http;
pub mod hub;
pub mod origin;
pub mod source;
pub mod tls;

pub use error::{Error, Result};
