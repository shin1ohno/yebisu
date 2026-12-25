//! What a device tells about typing that went wrong: the last calls of the
//! app, each reduced to its kind (docs/input-core.md, "What a device
//! reports").
//!
//! - [`word`]: what an entry can say; none of it is a character;
//! - `held`: a text or a key told by what the core holds, and made up again;
//! - `places`: numbers for terminals, surfaces and fields;
//! - `tape`: the entries that are kept; [`counts`]: how often something was
//!   seen; [`text`]: the text a person copies.
pub mod counts;
pub(crate) mod held;
mod places;
pub mod tape;
pub mod text;
pub mod word;

pub use counts::{Counted, Counts};
pub use held::{Old, Wanted, describe, spell, spell_key, spell_range, spell_release};
pub use tape::{Keep, Off, Tape, Trace};
pub use text::Record;
