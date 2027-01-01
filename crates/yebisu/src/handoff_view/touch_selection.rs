//! Option A: in explicit Select mode a finger drag claims GPUI's
//! `TouchDragEvent` stream and selects a range, as a pointer drag does.
//! Outside Select mode the offer is declined, so the recognizer keeps
//! taps, pans and long presses.
//!
//! Each check below is one gate with its own failing test when removed
//! (touch_selection_gate_tests.rs, touch_selection_stream_tests.rs).
//! States that already clear the handoff stamp (sheets, find, palette,
//! native fields, navigation, suspension, Shortcuts) are not repeated
//! here: `sync_handoff` turns Select off, `Handoff::cancel` retires the
//! touch owner, and an unready destination refuses the start. A later
//! phase needs no `sync_handoff` of its own: `selection_move_at` syncs,
//! and a new frame or destination retires the owner there. An open edit
//! menu needs no dismissal here either: its ticket names the selection,
//! so the claim's new range revokes it (`edit_menu.rs`).
use crate::{
    app::Smoke,
    handoff::{Selection, TouchOwner},
    input_geometry::InputGeometry,
};
use gpui::{Context, DispatchPhase, TouchDragEvent, TouchPhase, Window};
use std::sync::Arc;

/// Whether two geometries map window points to the same cells.
fn same_cells(a: &InputGeometry, b: &InputGeometry) -> bool {
    a.grid == b.grid
        && a.cell_width == b.cell_width
        && a.cell_height == b.cell_height
        && a.slide == b.slide
}

impl Smoke {
    /// Drops an owned in-flight range: window deactivation, an inactive
    /// scene, or a phase that is no longer valid. Never copies.
    pub(crate) fn abort_touch_selection(&mut self, cx: &mut Context<Self>) {
        if self.handoff.touch_owner.take().is_some() {
            self.handoff.selection = None;
            cx.notify();
        }
    }

    pub(crate) fn touch_selection(
        &mut self,
        event: &TouchDragEvent,
        phase: DispatchPhase,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if phase != DispatchPhase::Bubble {
            return;
        }
        if event.phase == TouchPhase::Started {
            self.touch_selection_start(event, hovered, window, cx);
            return;
        }
        let valid = self.handoff.touch_owner.as_ref().is_some_and(|owner| {
            same_cells(&owner.geometry, &self.terminal.geometry)
                && !self.front_layers.covers(event.start_position, window)
        });
        if !valid {
            self.abort_touch_selection(cx);
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        match event.phase {
            TouchPhase::Moved => self.selection_move_at(event.position, cx),
            TouchPhase::Ended => {
                self.selection_move_at(event.position, cx);
                self.handoff.touch_owner = None;
                self.selection_up(window, cx);
            }
            TouchPhase::Cancelled => self.abort_touch_selection(cx),
            TouchPhase::Started => {}
        }
    }

    fn touch_selection_start(
        &mut self,
        event: &TouchDragEvent,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented()
            || !hovered
            || !window.is_window_active()
            || self.front_layers.covers(event.start_position, window)
            // Command with a trusted keyboard keeps the touch for links
            // (terminal_links/open.rs); a stale modifier does not.
            || (self.terminal.link_hover.trusts_keyboard() && window.modifiers().platform)
        {
            return;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        if !self.handoff.select_mode
            // Select can be turned on while no stamp exists (suspended,
            // find paused); a range then belongs to no destination.
            || self.handoff.stamp.is_none()
            || !self.terminal.input.ready
            || self.terminal.input.holds_size()
        {
            return;
        }
        // Outside the grid (its padding) no cell is under the start.
        let Some(cell) = self.selection_cell(event.start_position, None) else {
            return;
        };
        let Some((_, surface)) = self.terminal.coherent_frame() else {
            return;
        };
        let frame = surface
            .popup
            .as_ref()
            .map(|popup| &popup.frame)
            .unwrap_or(&surface.frame)
            .clone();
        let geometry = self.terminal.geometry;
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.abort_touch_selection(cx);
            }
        });
        // No press came before this drag, and it is the user's next act.
        self.terminal.end_reason();
        self.input_transition(|this| {
            this.handoff.cancel();
            this.handoff.passive_highlight = false;
            this.handoff.tap_to_type = false;
            this.terminal.input.detach();
            this.terminal_focus.focus(window, cx);
            this.handoff.selection = Some(Selection {
                frame: Arc::new(frame),
                anchor: cell,
                end: cell,
                dragging: true,
            });
            this.handoff.touch_owner = Some(TouchOwner {
                geometry,
                _activation: activation,
            });
        });
        crate::qa_ax::count("touch_selection_claimed");
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
}
