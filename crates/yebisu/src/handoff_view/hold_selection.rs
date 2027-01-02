//! Touch and hold, then drag: the iPad's own way to select text, with no
//! Select mode and no keyboard. A finger held still on a terminal cell gets
//! the native edit menu, as before (`edit_menu_gestures.rs`). If it then
//! travels past the touch slop onto another cell before it lifts, the menu
//! goes and a range from the held cell follows the finger, as a pointer
//! drag's does; the lift ends the range (Copy on selection copies then). A
//! hold that never leaves its cell keeps its menu and selects nothing
//! (SH1-152 item 3).
//!
//! The range gets one menu, the edit bar (Copy, Copy as One Line, Paste,
//! Paste image, Cancel), hidden while the finger drags and placed at the
//! lift where iPadOS puts its edit menu: next to the range
//! (`shell/edit_bar_place.rs`). The lift shows no iPadOS edit menu: it
//! offers only Copy and Paste (herdr-uikit builds it), and shown at the lift
//! it sat beside the bar, two menus at once (SH1-758).
//!
//! Without this a finger outside Select mode had no way to start a range:
//! GPUI's recognizer turns a finger drag into a pan and synthesizes a tap's
//! press only at its release, so the pointer path (`selection_down`,
//! `selection_move`) only ever saw a trackpad or a mouse, and a stationary
//! long press only opened the menu.
//!
//! The range is a pointer selection in every other way: no `TouchOwner`,
//! so output elsewhere in the frame keeps it while its own cells are
//! unchanged (`sync_handoff`), and a fresh key or a pointer press ends it.
use crate::{
    app::Smoke,
    handoff::{Hold, Selection},
    hosts::mutants::{Mutant, mutated},
};
use gpui::{Context, Pixels, Point, Window};
use std::sync::Arc;

/// How far the held finger must travel before it selects: GPUI's default
/// touch slop (`GestureTuning::default`), so a finger resting on the edge
/// of a cell does not select by trembling.
const HOLD_SLOP: f64 = 8.;

impl Smoke {
    /// A long press on the terminal took the edit menu path (no link card):
    /// the cell under it may become the anchor of a range. Select mode
    /// claims finger drags itself and never reaches a long press.
    pub(crate) fn arm_hold_selection(&mut self, start: Point<Pixels>) {
        self.handoff.hold = if self.handoff.select_mode {
            None
        } else {
            self.selection_cell(start, None)
                .map(|cell| Hold::Armed { cell })
        };
    }

    /// The held finger moved to `position`.
    pub(crate) fn hold_selection_moved(
        &mut self,
        start: Point<Pixels>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.handoff.hold {
            Some(Hold::Armed { cell }) => {
                self.begin_hold_selection(cell, start, position, window, cx)
            }
            Some(Hold::Selecting) => self.selection_move_at(position, cx),
            None => {}
        }
    }

    fn begin_hold_selection(
        &mut self,
        held: (u16, u16),
        start: Point<Pixels>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (position - start).magnitude() <= HOLD_SLOP {
            return;
        }
        if mutated(Mutant::NoHoldSelection)
            || !window.is_window_active()
            || self.front_layers.covers(start, window)
        {
            self.handoff.hold = None;
            return;
        }
        // A new destination or frame since the press retires the hold, as
        // it retires every selection (`Handoff::sync` cancels).
        self.sync_handoff();
        if self.handoff.hold.is_none() || self.handoff.stamp.is_none() {
            self.handoff.hold = None;
            return;
        }
        let Some(end) = self.selection_cell(position, Some(held)) else {
            return;
        };
        if end == held {
            // Still on its own cell: the menu stays.
            return;
        }
        let Some(surface) = &self.terminal.live.surface else {
            self.handoff.hold = None;
            return;
        };
        let frame = surface
            .popup
            .as_ref()
            .map(|popup| &popup.frame)
            .unwrap_or(&surface.frame)
            .clone();
        // The menu the hold showed offered nothing for this range.
        self.edit_menu.gesture = None;
        self.dismiss_edit_menu(window);
        self.input_transition(|this| {
            this.handoff.yield_to_touch();
            this.handoff.passive_highlight = false;
            this.handoff.tap_to_type = false;
            this.terminal.input.detach();
            this.terminal_focus.focus(window, cx);
            this.terminal.shape = Default::default();
            this.handoff.selection = Some(Selection {
                frame: Arc::new(frame),
                anchor: held,
                end,
                dragging: true,
            });
            this.handoff.hold = Some(Hold::Selecting);
        });
        cx.notify();
    }

    /// The held finger lifted at `position`: a range it dragged out ends
    /// there and gets the edit bar as its one menu.
    pub(crate) fn hold_selection_ended(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handoff.hold.take() != Some(Hold::Selecting) {
            return;
        }
        self.selection_move_at(position, cx);
        self.selection_up(window, cx);
        if self
            .handoff
            .selection
            .as_ref()
            .is_some_and(|selection| !selection.dragging)
        {
            // The hold's own menu went when the range started, and a lift is
            // not a held press: no Cancelled follows it to dismiss a menu.
            self.edit_menu.gesture = None;
            self.place_edit_bar_at_selection();
            if mutated(Mutant::LiftNativeMenu) {
                let _ = self.present_edit_menu(position, window, cx);
            }
        }
    }

    /// The held contact was cancelled: a range it dragged out goes, and
    /// nothing is copied.
    pub(crate) fn hold_selection_cancelled(&mut self, cx: &mut Context<Self>) {
        if self.handoff.hold.take() == Some(Hold::Selecting) {
            self.handoff.selection = None;
            cx.notify();
        }
    }
}
