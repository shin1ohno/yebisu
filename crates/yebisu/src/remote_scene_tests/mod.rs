//! Tests of the surface as a whole: GPUI's test window on one side, a host at the
//! end of a socket pair on the other.
/// Records what GPUI would draw, and draws it without a GPU.
pub(super) mod easel;
mod fingers;
#[cfg(feature = "gallery-list")]
mod gallery;
mod host;
mod ime;
mod keyboard;
mod link;
mod pointer;
/// A surface in a window, and its host.
pub(crate) mod stage;
/// The stand-in host of the client's own tests, and recorded frames.
#[path = "../../../yebisu-scene-client/tests/support/mod.rs"]
pub(crate) mod support;
