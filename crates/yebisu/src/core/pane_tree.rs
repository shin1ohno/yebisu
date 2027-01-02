//! The pane tree lives in `yebisu-parity`, which the browser demo also runs.
pub(crate) use yebisu_parity::pane_tree::*;

/// Where a focus command goes from the focused pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneStep {
    /// In tree order, wrapping.
    Next,
    Previous,
    Toward(Direction),
}

#[cfg(test)]
#[path = "pane_geometry_tests.rs"]
mod geometry_tests;
