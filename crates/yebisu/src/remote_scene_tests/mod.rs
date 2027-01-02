//! Tests of the surface as a whole: GPUI's test window on one side, a host at the
//! end of a socket pair on the other.
mod cost;
/// Records what GPUI would draw, and draws it without a GPU.
pub(super) mod easel;
mod files;
mod fingers;
#[cfg(feature = "gallery-list")]
mod gallery;
mod host;
mod ime;
mod keyboard;
mod kitchen;
mod link;
mod noise;
mod pointer;
mod questions;
/// A surface in a window, and its host.
pub(crate) mod stage;
/// The stand-in host of the client's own tests, and recorded frames.
#[path = "../../../yebisu-scene-client/tests/support/mod.rs"]
pub(crate) mod support;
mod viewer;
