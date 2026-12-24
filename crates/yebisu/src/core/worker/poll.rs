//! The worker's read of its panes (N panes). It never waits: the worker's
//! signal says when a pane has something, however many panes the tab has.
use super::active::Active;
use sheprd_backend::{SurfaceUpdate, Terminal as _};
use std::time::Duration;

/// The pace of a pass in the history QA, whose observations need passes
/// though nothing happens. Its gate waits by itself while it runs.
pub(super) const QA_PACE: Duration = Duration::from_millis(8);

/// Reads every live pane once; true when a screen, or what it says about
/// typing, changed. An ended program is a new epoch (its pane closes after,
/// `close_ended`).
pub(super) fn drain(active: &mut Active, epoch: &mut u64) -> crate::Result<bool> {
    let mut changed = false;
    for (terminal, screen) in active.terminals.iter_mut().zip(&mut active.screens) {
        if screen.ended {
            continue;
        }
        for update in terminal.next(Duration::ZERO)? {
            if matches!(update, SurfaceUpdate::Ended(_)) {
                *epoch += 1;
            }
            screen.apply(update);
            changed = true;
        }
        // The modes of the very screen just read: a change of them alone
        // (a prompt that stops echoing draws nothing) is published too.
        let modes = terminal.modes();
        if screen.modes != modes {
            screen.modes = modes;
            changed = true;
        }
    }
    Ok(changed)
}
