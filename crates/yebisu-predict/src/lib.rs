//! Predicted local echo.
//!
//! The view tells the engine every key it sends (`Engine::key`) and every
//! screen the server confirms (`Engine::frame`). In between, `overlay` is the
//! engine's guess of what the pending keys will do to the confirmed screen.
//! The guess is only ever drawn over the confirmed screen, so once nothing is
//! pending the view shows exactly the server's screen.
//!
//! The server never says which keys a screen already contains. The engine
//! works that out by comparing the screen with the results it computed for
//! each number of pending keys, and withdraws its guess when none fits.
//!
//! Safety: nothing is drawn where echo has not been proven, so a password
//! prompt shows nothing. The engine keeps no text beyond the pending keys and
//! the input line they edit (in an editor: the rows of its window, as they
//! are and before the last changes), logs nothing, and counts without content.
//!
//! `editor` models vim, Neovim, nano and less, whose keys change a window;
//! everything else is one line (`engine`) or a box (`boxed`).
//!
//! Time is a `Duration` since any fixed origin the caller picks; the engine
//! has no clock, no thread and no I/O.

mod apply;
mod boxed;
mod boxfind;
mod boxkeys;
mod counters;
mod draw;
mod editor;
mod engine;
mod error;
mod field;
mod grid;
#[cfg(feature = "herdr")]
pub mod herdr;
mod key;
mod learn;
mod line;
mod overlay;
mod rtt;
mod screen;
mod sym;
mod wrap;

pub use counters::{BUCKETS_MS, Counters};
pub use engine::Engine;
pub use error::{Error, Result};
pub use key::{Key, Mods, Named};
pub use overlay::{Overlay, OverlayCell};
pub use screen::{Cell, Cursor, Hint, Screen, Style};

#[cfg(all(test, feature = "herdr"))]
mod box_lab_tests;
