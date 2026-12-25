//! The pane tree lives in `yebisu-parity`, which the browser demo also runs.
pub(crate) use yebisu_parity::pane_tree::*;

#[cfg(test)]
#[path = "pane_geometry_tests.rs"]
mod geometry_tests;
