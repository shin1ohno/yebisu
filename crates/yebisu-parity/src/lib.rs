//! Pure logic behind yebisu's surfaces that match the official Herdr app.
//!
//! No GPUI, UIKit, clock, thread, file or network in here: times come in as
//! milliseconds, and callers do the IO. The iPad app and the browser demo
//! (`crates/yebisu-parity-web`) run the same code. docs/parity.md is the
//! contract.

pub mod compose;
pub mod demo;
mod error;
pub mod family;
pub mod gesture;
pub mod inbox;
pub mod jump;
pub mod key_rows;
pub mod layout_memory;
pub mod machines;
pub mod map;
pub mod pane_tree;
pub mod rect;

pub use error::{Error, Result};
