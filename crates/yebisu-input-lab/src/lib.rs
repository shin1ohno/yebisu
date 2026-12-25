//! The input code against everything that can happen around it.
//!
//! [`app`] and [`uikit`] model the world, [`step`] names what can happen,
//! [`machine`] is the input code under test, [`ghost`] says what has to
//! arrive where, [`sim`] runs one order of events and [`explore`] all of them.

pub mod app;
mod behind;
mod canon;
mod choices;
mod expect;
pub mod explore;
pub mod fresh;
pub mod ghost;
mod korean;
pub mod legacy;
pub mod letters;
pub mod machine;
mod probe;
pub mod roam;
pub mod sim;
pub mod step;
mod tell;
pub mod trace;
mod typing;
pub mod uikit;
#[cfg(target_arch = "wasm32")]
mod wasm;
pub mod web;
