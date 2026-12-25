//! The key bar that a person can change: which keys are on each surface,
//! custom chords and snippets, and what a press does.
//!
//! Without a file, all three surfaces are today's (`catalog`). A surface
//! that nobody changed is not stored, so it follows a later default.
//!
//! - `catalog`: the built-in keys and the default tables.
//! - `Chord`: one key with modifiers, as text and as a label.
//! - `KeyRows`: the state. `KeyRows::apply` is the only way to change it.
//! - `view`: what a surface draws. `press`: what a press does.
//! - `quick_keys`: the keys to reach while the software keyboard is down.
//! - `Flick`: a touch on the arrow key.
//! - `decode` and `encode`: the file. The app reads and writes it.
//!
//! What this build does not know in a file is hidden and written back. Keys
//! that do not fit on a surface go to its menu. What fits nowhere is refused,
//! so that no file is silently cut.

pub mod catalog;
mod chord;
mod codec;
mod config;
mod custom;
mod edit;
mod flick;
mod press;
mod quick;
mod view;

pub use chord::{Chord, Mods, latched, shifted};
pub use codec::{decode, encode};
pub use config::{Entry, KeyRows, Surface, Zone};
pub use custom::{CustomAction, CustomKey, Draft, Hidden, Sends, Snippet};
pub use edit::{Applied, Edit};
pub use flick::{Arrow, Flick, Timer, arrow_at};
pub use press::{Effect, Press, press};
pub use quick::{Quick, Reach, quick_keys, quick_width};
pub use view::{Button, EDIT_ID, Item, MORE_ID, SurfaceView, view};
