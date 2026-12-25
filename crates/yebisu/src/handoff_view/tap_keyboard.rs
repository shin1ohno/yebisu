//! What a tap on the terminal does to the software keyboard: it asks for it,
//! or, with Settings › Input › Tap with the keyboard open: Hide keyboard,
//! puts a docked one away (issue 1173). The next tap finds none and asks.
use crate::{app::Smoke, layout::Size, shell::fit};
use gpui::{MouseDownEvent, MouseUpEvent, Pixels, Point, Window};

impl Smoke {
    /// The terminal was tapped.
    pub(crate) fn tap_keyboard(&self, window: &Window) {
        let hides = self.tap_would_hide(window);
        if hides {
            window.dismiss_virtual_keyboard();
        } else {
            self.request_terminal_keyboard(window, "terminal-tap");
        }
        self.observation
            .record(serde_json::json!({"kind": "keyboard-tap", "hides": hides}));
    }

    fn tap_would_hide(&self, window: &Window) -> bool {
        let viewport = window.viewport_size();
        let size = Size::new(f32::from(viewport.width), f32::from(viewport.height));
        self.feel.tap_hides_keyboard
            && fit::software_keyboard_docked(
                size,
                &self.platform_insets(window).ime,
                self.text_scale.in_force,
            )
    }

    /// A press that starts no selection asks for the keyboard at once. One
    /// that would hide it waits for its release: it may still be a drag.
    pub(super) fn press_keyboard(&mut self, event: &MouseDownEvent, window: &Window) {
        self.handoff.keyboard_press = self
            .tap_would_hide(window)
            .then(|| self.selection_cell(event.position, None))
            .flatten();
        if self.handoff.keyboard_press.is_none() {
            self.tap_keyboard(window);
        }
    }

    pub(super) fn keyboard_press_moved(&mut self, position: Point<Pixels>) {
        if let Some(pressed) = self.handoff.keyboard_press
            && self.selection_cell(position, Some(pressed)) != Some(pressed)
        {
            self.handoff.keyboard_press = None;
        }
    }

    /// A tap that a program took (terminal_tap.rs) does to the keyboard what
    /// any tap does, once: a press that started no selection (`selecting`)
    /// had its turn when it went down, or waits for this release. The second
    /// click of a quick pair leaves the keyboard the first one put away.
    pub(crate) fn program_tap_keyboard(
        &mut self,
        selecting: bool,
        event: &MouseUpEvent,
        window: &Window,
    ) {
        if event.click_count >= 2 && self.feel.tap_hides_keyboard {
            self.handoff.keyboard_press = None;
        } else if selecting {
            self.tap_keyboard(window);
        } else {
            self.keyboard_press_released(window);
        }
    }

    pub(super) fn keyboard_press_released(&mut self, window: &Window) {
        if self.handoff.keyboard_press.take().is_some() {
            self.tap_keyboard(window);
        }
    }
}
