//! The recorder of one host: watches its herdr-core sessions, keeps what every
//! terminal shows, and serves it to yebisu. The contract is docs/night-replay.md.
//!
//! - [`core`]: herdr-core's protocol and private files, as an observer sees them;
//! - [`capture`]: every terminal as a complete sequence of events, or a declared gap;
//! - [`mask`]: no secret value leaves this process;
//! - [`store`]: segments, keys and indexes on disk;
//! - [`import`]: session records of the agents' own programs;
//! - [`text`]: what was shown and what was imported, as search index files;
//! - [`night`]: the report's view of the store, and any screen again;
//! - [`serve`]: the iPad's side of the wire;
//! - [`journal`]: the recorder's own life;
//! - [`cli`], [`control`], [`config`], [`service`]: commands, settings, and running
//!   as a user service.
//!
//! On iOS, where the workspace is linted as a whole, this crate is empty.
#![cfg(not(target_os = "ios"))]

pub mod capture;
pub mod cli;
pub mod config;
pub mod control;
pub mod core;
mod error;
pub mod herdr1;
pub mod import;
pub mod journal;
mod limits;
pub mod mask;
mod memory;
pub mod night;
pub mod serve;
pub mod service;
pub mod store;
pub mod text;

pub use error::{Error, Result};
