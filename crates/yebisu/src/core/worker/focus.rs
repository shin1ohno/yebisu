//! Next, Previous and the arrows between panes, resolved here against the
//! tree as the commands before them left it. A split still on its way when
//! the key was pressed counts, as does a focus that just moved.
use super::{Queued, Workspace, active_layout};
use crate::core::{
    Command,
    pane_tree::{PaneStep, layout, neighbour},
    store::Saved,
};

/// `queued` with a pane step turned into the pane it leads to. A step that
/// leads nowhere names no pane, which `Command::Focus` ignores.
pub(super) fn resolved(mut queued: Queued, workspace: &Workspace) -> Queued {
    if let Command::FocusPane(step) = queued.command {
        let next = active_layout(workspace).and_then(|saved| target(saved, step));
        queued.command = Command::Focus(next.unwrap_or(usize::MAX));
    }
    queued
}

fn target(saved: &Saved, step: PaneStep) -> Option<usize> {
    let count = saved.ids.len();
    if count < 2 {
        return None;
    }
    let focused = saved.active.min(count - 1);
    match step {
        PaneStep::Next => Some((focused + 1) % count),
        PaneStep::Previous => Some((focused + count - 1) % count),
        PaneStep::Toward(direction) => {
            // The canvas `actions.rs` judges the arrows on.
            let laid = layout(&saved.layout()?, 4096, 4096, None);
            let rects = laid.fits.then_some(laid.rects)?;
            neighbour(&rects, focused, direction)
        }
    }
}
