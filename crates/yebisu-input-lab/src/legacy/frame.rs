//! What happens between two things a person does: GPUI draws a frame and the
//! 33 ms poll runs, several times.
//!
//! The lab calls this once at the end of every step. In 2c5fd08 a draw also
//! precedes every KeyDown if anything changed (gpui window.rs:6330-6333),
//! which the draw at the end of the step before stands for.
use super::{Focus, Legacy, World};
use crate::machine::Out;

impl Legacy {
    /// Draws until nothing changes any more.
    pub(super) fn frames(&mut self, w: &mut World<'_>) {
        for _ in 0..4 {
            let mut before = self.clone();
            self.poll(w);
            self.draw(w);
            // Detaching under an open surface counts the revision up.
            let mut after = self.clone();
            before.settle();
            after.settle();
            if before == after {
                return;
            }
        }
    }

    /// `Smoke::render` (app.rs:309-357), the parts that decide about input,
    /// in their order, and the end of `Window::draw`.
    fn draw(&mut self, w: &mut World<'_>) {
        self.reconcile_host_entry(w.app);
        // `frames` moves: a retired field is no longer GPUI's handler.
        self.find_handoff.undrawn = false;
        if let Some(retiring) = &mut self.palette.retiring {
            retiring.undrawn = false;
        }
        // new_space.rs:317-336 `prepare_new_space`.
        if self.new_space {
            self.view_mut().needs_focus = false;
            self.focus = Focus::NewSpace;
        }
        self.reconcile_palette(w);
        self.sync_handoff(w.app);
        // terminal_view.rs:405-419 `render_terminal`.
        if self.view().needs_focus && self.find.is_none() && !self.input_modal() {
            self.focus_terminal();
            self.view_mut().needs_focus = false;
        }
        self.restore_pending_terminal_keys(w);
        if self.find_handoff.needs_request && self.find.is_none() {
            self.refresh_terminal_input(w.app);
            self.request_find_retirement(false, w);
        }
        // shell/fit.rs:280-292 `render_too_small`: a latch ends when the
        // band goes away.
        if !self.band_shown(w.app) || w.app.small {
            self.band = Default::default();
        }
        self.input_mut().hold_for_size(w.app.small);
        // `publish_native_edits` (terminal_controls.rs:28-41).
        self.refresh_terminal_input(w.app);
        self.sync_handoff(w.app);
        self.paint_sync(w.app);
        self.handler = self.focused_handler();
        self.keyboard = self.gate_takes_text(w.app);
        // A reopened palette asks after two more frames.
        if std::mem::take(&mut self.retirement.local_wanted) {
            self.request_text_retirement(w);
        }
    }

    pub(super) fn focus_terminal(&mut self) {
        self.focus = Focus::Terminal;
    }

    /// terminal_controls.rs:105-119.
    pub(super) fn restore_terminal_keys(&mut self, w: &mut World<'_>) {
        self.refresh_terminal_input(w.app);
        if self.input().destination.is_some() {
            self.focus_terminal();
            w.out.push(Out::Keyboard);
            self.view_mut().restore_keys = false;
            self.request_text_retirement(w);
        }
    }

    /// terminal_controls.rs:121-149.
    fn restore_pending_terminal_keys(&mut self, w: &mut World<'_>) {
        if !self.view().restore_keys
            || !self.active
            || self.view().navigating
            || self.find.is_some()
            || self.input_modal()
            || self.palette.is_open()
        {
            return;
        }
        self.refresh_terminal_input(w.app);
        if !w.connected() || !self.input().ready {
            return;
        }
        self.view_mut().restore_keys = false;
        self.restore_terminal_keys(w);
    }

    /// Makes equal states equal: of the counters only "the current one" and
    /// "an older one" can be told apart by the code, so they become 1 and 0.
    pub(super) fn settle(&mut self) {
        let (epoch, generation, selection) =
            (self.view().epoch, self.view().generation, self.selection);
        let revision = self.input().retirement_revision();
        let owner = |owner: &mut super::surfaces::Owner| {
            owner.generation = u16::from(owner.generation == generation);
            owner.selection = u16::from(owner.selection == selection);
            if let Some(destination) = &mut owner.destination {
                destination.settle(epoch);
            }
        };
        for session in [&mut self.palette.session, &mut self.palette.retiring]
            .into_iter()
            .flatten()
        {
            owner(&mut session.owner);
        }
        self.settle_tickets(owner, revision);
        if let Some(bar) = &mut self.find {
            bar.scope.settle(epoch);
        }
        if let Some(destination) = &mut self.band.destination {
            destination.settle(epoch);
        }
        if let Some(native) = &mut self.native {
            native.revision_at_open = u16::from(native.revision_at_open == revision);
        }
        self.settle_handoff();
        self.settle_path();
        for view in &mut self.views {
            let epoch = view.epoch;
            view.input.settle(epoch);
            view.epoch = 1;
            view.generation = 1;
        }
        self.selection = 1;
        if self.clicking != Some(self.focus) {
            self.clicking = None;
        }
    }
}
