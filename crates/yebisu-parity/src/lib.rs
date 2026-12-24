//! Pure logic behind yebisu's surfaces that match the official Herdr app.
//!
//! No GPUI, UIKit, clock, thread, file or network in here: times come in as
//! milliseconds, and callers do the IO. The iPad app and the browser demo
//! (`crates/yebisu-parity-web`) run the same code.

mod error;
pub mod pane_tree;
pub mod rect;

pub use error::{Error, Result};
