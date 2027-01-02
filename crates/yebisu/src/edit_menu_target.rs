//! The pane an edit menu was opened on. A long press or a secondary click
//! does not move the focus, but Paste goes to the focused pane, so a Paste
//! chosen over another pane focuses that pane first.
use crate::{app::Smoke, terminal::InputTarget, terminal_input::Destination};
use gpui::{Context, Pixels, Point, Window};
use std::time::{Duration, Instant};

/// How long a Paste waits for its pane to take the focus.
const WAIT: Duration = Duration::from_secs(5);
const GONE: &str = "Not pasted: the pane did not take the focus";
/// Why a Paste is refused that the open menu may no longer give.
pub(super) const STALE: &str = "Not pasted: the terminal changed under the menu";

/// A Paste waiting for `pane`'s focus.
pub(crate) struct PendingPaste {
    pane: String,
    from: Destination,
    board: u64,
    until: Instant,
}

impl Smoke {
    /// The pane drawn at `at`, unless it already is the input's.
    pub(super) fn unfocused_pane_at(&self, at: Point<Pixels>) -> Option<String> {
        let (_, surface) = self.terminal.coherent_frame()?;
        if surface.popup.is_some() {
            return None;
        }
        let (column, row) = self.terminal.geometry.cell_at(&surface, at, None)?;
        let pane = surface
            .panes
            .iter()
            .find(|pane| crate::terminal::in_rect(pane.inner_rect, column, row))?;
        let stamp = self.handoff.stamp.as_ref()?;
        (stamp.destination.target != InputTarget::Pane(pane.pane_id.clone()))
            .then(|| pane.pane_id.clone())
    }

    /// Whether a focused terminal can take a Paste now. One during a resize
    /// waits in line (`clipboard.rs`).
    pub(crate) fn takes_paste(&self) -> bool {
        let ticket = self.handoff.core_ticket.as_ref();
        self.terminal.input.destination.is_some()
            && !self.terminal.input.holds_size()
            && self.handoff.workers == 0
            && ticket.is_none_or(|ticket| ticket.is_finished())
    }

    /// Paste on a link's card: what the edit menu's Paste at `at` does, which
    /// the card stands in for. The menu would have focused the terminal.
    pub(crate) fn paste_at(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminal_focus.focus(window, cx);
        self.dismiss_edit_menu(window);
        let allowed = self
            .native_edit_availability(window)
            .is_some_and(|edits| edits.paste);
        if allowed {
            // The host may have moved the focus since the last poll.
            self.refresh_terminal_input();
            self.sync_handoff();
            self.edit_menu.pressed = self.unfocused_pane_at(at);
            self.paste_from_menu(cx);
        } else {
            self.refuse_paste(STALE, cx);
        }
    }

    /// The menu's Paste, into the pane the menu was opened on.
    pub(super) fn paste_from_menu(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.edit_menu.pressed.take() else {
            self.start_paste(false, cx);
            return;
        };
        if let Some(stamp) = self.handoff.stamp.clone()
            && self.focus_drawn_pane(&pane, cx)
        {
            self.edit_menu.paste = Some(PendingPaste {
                pane,
                from: stamp.destination,
                board: stamp.selection,
                until: Instant::now() + WAIT,
            });
        } else {
            self.terminal.live.status = GONE.into();
            self.refuse_paste(GONE, cx);
        }
        cx.notify();
    }

    /// Every poll: the Paste goes once its pane is the input's destination,
    /// and is dropped when the focus went elsewhere or the time is up.
    pub(crate) fn poll_menu_paste(&mut self, cx: &mut Context<Self>) {
        let Some(paste) = self.edit_menu.paste.take() else {
            return;
        };
        self.refresh_terminal_input();
        self.sync_handoff();
        let now = self.handoff.stamp.as_ref().map(|stamp| &stamp.destination);
        let same_place = self.board.selection == paste.board
            && now.is_none_or(|now| {
                now.generation == paste.from.generation && now.boot == paste.from.boot
            });
        let target = now.map(|now| &now.target);
        if same_place
            && target == Some(&InputTarget::Pane(paste.pane.clone()))
            && self.terminal.input.ready
        {
            self.start_paste(false, cx);
            return;
        }
        let expected = target.is_none_or(|target| {
            *target == paste.from.target || *target == InputTarget::Pane(paste.pane.clone())
        });
        if same_place && expected && Instant::now() < paste.until {
            self.edit_menu.paste = Some(paste);
        } else {
            self.terminal.live.status = GONE.into();
            self.refuse_paste(GONE, cx);
        }
    }
}

#[cfg(test)]
#[path = "edit_menu_target_tests.rs"]
mod tests;
