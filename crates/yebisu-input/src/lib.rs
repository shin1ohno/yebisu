//! One decision for every key and every piece of text: they go once to the
//! place that shows the cursor. The contract is in docs/input-core.md.
//!
//! - [`world`]: what the app shows, and the place that follows from it;
//! - [`key`]: presses; [`document`]: text with a selection and marked text;
//! - [`core`]: the state machine, with the rules for presses (`press`), for
//!   UIKit's text callbacks (`native`) and for what waits (`outbox`);
//! - [`effect`]: what the app is asked to do.

mod accent;
pub mod core;
pub mod document;
pub mod effect;
mod error;
mod field;
pub mod key;
mod native;
mod outbox;
mod press;
mod syllable;
pub mod world;

pub use crate::{
    core::{Core, Native},
    document::Document,
    effect::{Answer, Effect, FieldEvent, Item, Keymap, NoKeys, Phase, Route, Why},
    error::{Error, Result},
    key::{Mods, Stroke},
    world::{
        Accept, Arrival, Dest, Field, FieldId, Layer, LayerId, Options, Place, Quiet, Slot, Where,
        World,
    },
};
