//! Clients of the terminal servers of this user on this host: Herdr 1 and
//! herdr-core (Herdr 2). They only read, except where a person types from the
//! open app ([`crate::terminals`]). They never start, stop or resize anything.
//!
//! ```text
//! discover ──▶ follow (one task per server) ──▶ Directory ──▶ source::herdr
//!                                                   └──────▶ terminals, Locator
//! ```
//!
//! - [`directory`]: the latest state of every running server;
//! - [`discover`]: finds the servers and follows each;
//! - [`locate`]: names the terminal a program runs in, for the other sources;
//! - [`api`], `follow`: Herdr 1; [`core`]: herdr-core;
//! - `boot`: tells one run of a server from the next; `process`: what the
//!   system says about a process.
//!
//! Everything a server sends is untrusted and bounded before it is parsed.

pub mod api;
pub mod boot;
pub mod core;
pub mod directory;
pub mod discover;
mod error;
mod follow;
mod label;
mod lines;
pub mod locate;
pub(crate) mod process;

pub use error::{Error, Result};
