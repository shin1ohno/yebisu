//! The worker's read of its panes (N panes): one bounded wait per pass, on a
//! live pane taken in turn; the others are drained without waiting, so an
//! idle pass takes at most 8 ms however many panes the tab has.
use super::{active::Active, failure, viewer::Viewer};
use crate::core::{screen::Screen, store::Saved};
use sheprd_backend::{Size, SurfaceUpdate, Terminal as _};
use std::time::{Duration, Instant};

/// Reads every live pane once; true when a screen changed. An ended
/// program is a new epoch (its pane closes after, `close_ended`). A pane
/// whose machine never paints is shown as not reachable.
pub(super) fn drain(
    active: &mut Active,
    (saved, size): (&Saved, Size),
    pass: &mut usize,
    epoch: &mut u64,
) -> crate::Result<bool> {
    let waiter = waiter(&active.screens, pass);
    let mut changed = false;
    for (index, (terminal, screen)) in active
        .terminals
        .iter_mut()
        .zip(&mut active.screens)
        .enumerate()
    {
        if screen.ended {
            continue;
        }
        let wait = if Some(index) == waiter {
            Duration::from_millis(8)
        } else {
            Duration::ZERO
        };
        let updates = match (terminal.next(wait), saved.ids.get(index)) {
            (Ok(updates), _) => updates,
            (Err(error), Some(id)) if failure::one_pane(id.as_str(), &error) => {
                *terminal = Viewer::absent();
                *screen = Screen::absent(id.as_str(), size);
                *epoch += 1;
                changed = true;
                continue;
            }
            (Err(error), _) => return Err(error.into()),
        };
        for update in updates {
            if matches!(update, SurfaceUpdate::Ended(_)) {
                *epoch += 1;
            }
            changed |= screen.apply(update);
        }
        if let Some(pictures) = terminal.pictures() {
            screen.pictures = pictures;
            changed = true;
        }
        changed |= screen.hide_held_cursor(Instant::now());
        let alternate = terminal.alternate_screen();
        changed |= std::mem::replace(&mut screen.alternate, alternate) != alternate;
    }
    Ok(changed)
}

/// The live pane that waits this pass: the next one at or after
/// `pass` modulo the pane count, so every live pane takes its turn. `None`
/// when every pane has ended (the worker then sleeps instead).
pub(super) fn waiter(screens: &[Screen], pass: &mut usize) -> Option<usize> {
    let count = screens.len();
    if count == 0 {
        return None;
    }
    let start = *pass % count;
    *pass = pass.wrapping_add(1);
    (0..count)
        .map(|offset| (start + offset) % count)
        .find(|&index| !screens[index].ended)
}

#[cfg(test)]
#[path = "poll_tests.rs"]
mod tests;
