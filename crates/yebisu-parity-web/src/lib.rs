//! The browser demo: `yebisu-parity` behind one screen (CONTRACT.md).
//!
//! Every rule comes from `yebisu-parity`. This crate keeps which view is open,
//! runs the demo herd, and turns the state into JSON for page/play.js. It is
//! not part of the iPad app.
#![deny(missing_docs)]

mod abi;
mod keys;
mod play;
mod sheet;
mod view;

pub use play::Play;
