//! Scroll motion over the terminal (a finger's pan and its momentum, a
//! trackpad's two fingers, a wheel) goes to the pane under the pointer as
//! Herdr wheel input: Herdr scrolls its scrollback, or reports the wheel to a
//! program that reads the mouse, or sends the alternate screen's arrow keys.
use crate::{
    app::Smoke,
    input_geometry::InputGeometry,
    terminal::{InputTarget, popup_origin},
    terminal_input::Destination,
    upstream::wheel::{DEFAULT_MOUSE_SCROLL_LINES, WheelTarget, wheel_rows, wheel_target},
};
use gpui::{
    Context, DispatchPhase, HitboxBehavior, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent,
    Window, canvas, prelude::*, px,
};

#[path = "terminal_wheel/page_keys.rs"]
mod page_keys;
#[path = "terminal_wheel/scrollbar.rs"]
pub(crate) mod scrollbar;

/// Wheel scrolling draws Herdr 1 scrollback between rows (issue #137 PR 4,
/// owner decision 5). yebisu has no setting for it yet; the fork's default.
pub(crate) const DEFAULT_SMOOTH_SCROLL: bool = true;

use sheprd_client::{
    Method,
    protocol::{
        ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, PaneSurfaceFrame,
        PaneSurfacePane,
    },
};

impl Smoke {
    /// A hitbox over the terminal's content area that takes scroll events.
    /// It paints nothing. Absolute, so it lies over the edit menu's canvas
    /// instead of being laid out below it and clipped.
    pub(crate) fn terminal_wheel_canvas(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity().downgrade();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let (dragged, dragged_from) = (entity.clone(), hitbox.clone());
                let (moved, released) = (entity.clone(), entity.clone());
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    // An occluding sheet or popover in front takes the scroll.
                    let here = hitbox.should_handle_scroll(window);
                    let _ = entity.update(cx, |this, cx| match phase {
                        DispatchPhase::Capture => this.end_covered_swipe(event, here, window, cx),
                        DispatchPhase::Bubble if here => this.terminal_wheel(event, window, cx),
                        DispatchPhase::Bubble => {}
                    });
                });
                Smoke::follow_drag_outside(dragged, dragged_from, window);
                // A dragged scroll thumb follows outside the terminal too.
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = moved.update(cx, |this, cx| this.thumb_pointer_moved(event, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = released
                            .update(cx, |this, cx| this.thumb_pointer_up(event, window, cx));
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub(crate) fn terminal_wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.front_layers.covers(event.position, window) {
            return;
        }
        // What was pressed is no longer under the pointer.
        self.handoff.click = None;
        // A scroll outside an open link card closes it, then scrolls once.
        self.url_card_outside_scroll(cx);
        if self.swipe_for_arrows(event, window, cx) {
            return;
        }
        if self.find.is_some()
            || self.find_handoff.paused
            || self.terminal.input.composition.marked.is_some()
            || self.input_modal()
            || self.terminal.navigating.is_some()
            || self.actions.palette.is_open()
        {
            return;
        }
        self.refresh_terminal_input();
        self.sync_handoff();
        if self.handoff.blocks_input()
            || !self.terminal.input.ready
            || self.terminal.input.holds_size()
        {
            return;
        }
        let Some(destination) = self.terminal.input.destination.clone() else {
            return;
        };
        let Some((_, surface)) = self.terminal.coherent_frame() else {
            return;
        };
        let geometry = self.terminal.geometry;
        let Some(target) = pointed_target(&geometry, &surface, event.position) else {
            return;
        };
        // Sideways motion that no program reads goes on to the coast stop
        // behind this canvas (terminal_view.rs), which ends its momentum: a
        // coast that moves nothing would only take the next tap.
        if target.mouse_reporting || !sideways(event) {
            cx.stop_propagation();
        }
        let event = &self.feel.scroll_speed.scaled(event);
        let mut steps = self.terminal.wheel.steps(
            &target,
            event,
            geometry.cell_width,
            geometry.cell_height,
            DEFAULT_MOUSE_SCROLL_LINES,
        );
        // Scrollback follows the OS's motion exactly (smooth scroll);
        // anything else, such as a program reading the wheel, gets whole
        // steps as they accumulate.
        let smooth = match &target.target {
            InputTarget::Pane(id) if self.slides_allowed(&surface) => {
                self.terminal.presentation.wheel(
                    id,
                    wheel_rows(event, geometry.cell_height, DEFAULT_MOUSE_SCROLL_LINES),
                )
            }
            InputTarget::Pane(_) | InputTarget::Popup(_) => None,
        };
        if let Some(lines) = smooth {
            steps.lines = lines;
            // The motion is spent here; the whole-line path must not count it again.
            self.terminal.wheel.drop_lines();
        }
        let events = target
            .wheel_events(steps, event.modifiers)
            .collect::<Vec<_>>();
        if events.is_empty() {
            if smooth.is_some() {
                // The drawing moves with every delta, before any surface lands.
                cx.notify();
            }
            return;
        }
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        let receipt = wheel_receipt(&target.target, &events);
        if let Err(error) = self.send_wheel(&destination, &target.target, events) {
            self.terminal.live.status = error.to_string();
            self.terminal.wheel = Default::default();
            // The rows asked for never left, so nothing may wait on them.
            self.terminal.presentation.scroll.clear();
            cx.notify();
            return;
        }
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.observation.record(receipt);
        cx.notify();
    }

    /// Whether wheel scrolling may draw panes between rows (fork
    /// `window/input.rs` `slides_allowed`): Herdr 1 only, since a Herdr 2
    /// pane's position is not known; images paint with the whole grid, which
    /// never slides; and a popup stays on its rows. A pane reading the
    /// mouse or on the alternate screen gets whole steps (`SmoothScroll::wheel`).
    pub(crate) fn slides_allowed(&self, surface: &PaneSurfaceFrame) -> bool {
        DEFAULT_SMOOTH_SCROLL
            && self.terminal.core.is_none()
            && surface.graphics.placements.is_empty()
            && surface.popup.is_none()
    }

    /// Mouse input for `pane`, which need not be the focused one. Herdr 1 takes
    /// the pane's events in one message; the Herdr 2 worker writes each to the
    /// pane's own terminal.
    pub(crate) fn send_wheel(
        &self,
        destination: &Destination,
        pane: &InputTarget,
        events: Vec<ClientPaneInputEvent>,
    ) -> crate::Result<()> {
        let Some(core) = &self.terminal.core else {
            return self.terminal.link.send_wheel(destination, pane, events);
        };
        let InputTarget::Pane(id) = pane else {
            return Ok(());
        };
        for event in events {
            core.send(crate::core::Command::Wheel {
                destination: destination.clone(),
                pane: id.clone(),
                event,
            })?;
        }
        Ok(())
    }

    /// Starting a composition while the focused pane shows its scrollback
    /// returns it to the bottom first, so the composition and its candidate
    /// window sit at the input position (owner decision 6).
    pub(crate) fn compose_started_at_bottom(&mut self, window: &mut Window) {
        let Some(InputTarget::Pane(id)) = self
            .terminal
            .input
            .destination
            .as_ref()
            .map(|destination| destination.target.clone())
        else {
            return;
        };
        if self.scroll_to_bottom(&id) {
            // UIKit asks for the candidate rectangle again once the bottom lands.
            window.invalidate_character_coordinates();
        }
    }

    /// Returns `pane_id` to its bottom when it shows its scrollback. Herdr 1
    /// gets `pane.scroll`, or the wheel when it lacks that method; a Herdr 2
    /// pane's emulator gets the wheel. The wheel only ever goes to a pane that
    /// reads neither the mouse nor the alternate screen: a program would read
    /// it as reports or arrow keys. Returns whether a request was made.
    pub(crate) fn scroll_to_bottom(&mut self, pane_id: &str) -> bool {
        self.scroll_history(pane_id, 0)
    }

    /// Whether `scroll_history` can move `pane`.
    pub(crate) fn scrolls_history(&self, pane: &PaneSurfacePane) -> bool {
        pane.scroll.is_some() && self.can_scroll(pane)
    }

    /// Scrolls `pane_id` to `wanted` rows above its bottom, by the ways of
    /// `scroll_to_bottom`.
    pub(crate) fn scroll_history(&mut self, pane_id: &str, wanted: u64) -> bool {
        let surface = self.terminal.live.surface.as_ref();
        let offset = surface
            .and_then(|surface| surface.panes.iter().find(|pane| pane.pane_id == pane_id))
            .and_then(|pane| pane.scroll)
            .map(|scroll| scroll.offset_from_bottom)
            .filter(|offset| *offset != wanted);
        offset.is_some_and(|offset| self.scroll_pane(pane_id, offset, wanted))
    }

    /// Whether `scroll_pane` can move `pane` (see there).
    fn can_scroll(&self, pane: &PaneSurfacePane) -> bool {
        !(pane.mouse_reporting || pane.alternate_screen_active)
            || (self.terminal.core.is_none()
                && Method::PaneScroll.advertised_in(&self.terminal.live.methods))
    }

    /// Asks Herdr 1 to show `pane_id` from `to` rows above its bottom.
    fn request_scroll(
        &self,
        destination: &Destination,
        pane_id: &str,
        to: u64,
    ) -> crate::Result<String> {
        let link = &self.terminal.link;
        let handle = link.handle.as_ref();
        let params = serde_json::json!({"pane_id": pane_id, "offset_from_bottom": to});
        handle
            .ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?
            .request(&destination.boot, Method::PaneScroll, params)
            .map_err(|error| crate::Error::Ssh(error.to_string()))
    }

    /// Moves `pane_id` from `from` rows above its bottom to `to`, by the ways
    /// `scroll_to_bottom` names. Returns whether a request was made.
    fn scroll_pane(&mut self, pane_id: &str, from: u64, to: u64) -> bool {
        let Some(destination) = self.terminal.input.destination.clone() else {
            return false;
        };
        let surface = self.terminal.live.surface.as_ref();
        let pane = surface.and_then(|surface| surface.panes.iter().find(|p| p.pane_id == pane_id));
        if !pane.is_some_and(|pane| self.can_scroll(pane)) {
            return false;
        }
        let asks = self.terminal.core.is_none()
            && Method::PaneScroll.advertised_in(&self.terminal.live.methods);
        if !asks {
            // Without the method, the wheel scrolls the scrollback.
            return self.scroll_by_wheel(pane_id, from, to);
        }
        if self.terminal.link.handle.is_none() {
            return false;
        }
        if let Err(error) = self.request_scroll(&destination, pane_id, to) {
            self.terminal.live.status = error.to_string();
        }
        true
    }

    /// Scrolls `pane_id`, whose program must read neither the wheel nor the
    /// alternate screen's arrow keys, from one offset to the other.
    fn scroll_by_wheel(&mut self, pane_id: &str, from: u64, to: u64) -> bool {
        let Some(destination) = self.terminal.input.destination.clone() else {
            return false;
        };
        // The emulator scrolls its own history; one event, any count.
        let event = ClientPaneInputEvent::Mouse {
            kind: if to > from {
                ClientMouseKind::ScrollUp
            } else {
                ClientMouseKind::ScrollDown
            },
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines: u16::try_from(to.abs_diff(from)).unwrap_or(u16::MAX),
        };
        let pane = InputTarget::Pane(pane_id.to_owned());
        if let Err(error) = self.send_wheel(&destination, &pane, vec![event]) {
            self.terminal.live.status = error.to_string();
        }
        true
    }
}

/// Whether `event` moves sideways only, as a finger's pan does once GPUI has
/// locked its axis.
fn sideways(event: &ScrollEvent) -> bool {
    match event.delta {
        ScrollDelta::Pixels(delta) => delta.x != px(0.) && delta.y == px(0.),
        ScrollDelta::Lines(delta) => delta.x != 0. && delta.y == 0.,
    }
}

/// The pane or popup under `position` as the terminal draws it. Panes are
/// drawn framed, not at their cell rectangle, so the drawn cell is mapped
/// back to the surface's own coordinates first.
pub(crate) fn pointed_target(
    geometry: &InputGeometry,
    surface: &PaneSurfaceFrame,
    position: gpui::Point<gpui::Pixels>,
) -> Option<WheelTarget> {
    let (column, row) = geometry.cell_at(surface, position, None)?;
    let (cell_width, cell_height) = (geometry.cell_width, geometry.cell_height);
    let (x, y) = surface.popup.as_ref().map_or((0., 0.), |popup| {
        let origin = popup_origin(&surface.frame, &popup.frame, cell_width, cell_height);
        (f32::from(origin.x), f32::from(origin.y))
    });
    wheel_target(
        surface,
        x + (f32::from(column) + 0.5) * cell_width,
        y + (f32::from(row) + 0.5) * cell_height,
        cell_width,
        cell_height,
    )
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
fn wheel_receipt(target: &InputTarget, events: &[ClientPaneInputEvent]) -> serde_json::Value {
    let (InputTarget::Pane(id) | InputTarget::Popup(id)) = target;
    let events = events
        .iter()
        .filter_map(|event| match event {
            ClientPaneInputEvent::Mouse { kind, lines, .. } => {
                Some(serde_json::json!({"kind": format!("{kind:?}"), "lines": lines}))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    serde_json::json!({"kind": "terminal-wheel", "pane": id, "events": events})
}

#[cfg(test)]
#[path = "terminal_wheel_tests.rs"]
mod tests;
