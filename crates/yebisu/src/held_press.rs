//! Where each key that is down was pressed. A hand can hold a key while the
//! focus moves, a sheet closes or a command is on its way, and the repeats
//! arrive at whatever takes input then. They must not reach a pane the press
//! was not meant for: a held Ctrl-C would interrupt the program there.
//!
//! The app repeats a key that it took (`is_held`). One that it left to UIKit
//! comes again as text, without a KeyDown (herdr-uikit, text_input/keys.rs).
use crate::{app::Smoke, find::closing_press::oldest_hold, terminal_input::Destination};
use gpui::{Context, IntoElement, KeyDownEvent, KeyUpEvent, Window, canvas, div, prelude::*};

/// A key that is down.
#[derive(Default)]
pub(crate) struct Press {
    /// The pane it was pressed in; `None` when no pane took it.
    pane: Option<Destination>,
    /// What UIKit types for it.
    text: Option<String>,
}

impl Smoke {
    /// Wraps the app's root, which hears every key before a field, a sheet or
    /// the terminal handles it. A press belongs to no pane until the terminal
    /// claims it, so none that something else took is forgotten.
    ///
    /// GPUI sends a key along the path of the focused element, and the Hosts
    /// sheet over a terminal draws none for the handle it focuses. It gets one
    /// here, without an area, so no tap moves the focus to it.
    pub(crate) fn hear_presses(
        &self,
        root: impl IntoElement,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let focus = self.focus.clone();
        div()
            .size_full()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                if !event.is_held {
                    let press = Press {
                        pane: None,
                        text: event.keystroke.key_char.clone(),
                    };
                    let key = event.keystroke.key.clone();
                    this.actions.pressed.insert(key, press);
                }
            }))
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                this.actions.pressed.remove(&event.keystroke.key);
            }))
            .child(
                canvas(
                    move |_, window, cx| window.set_focus_handle(&focus, cx),
                    |_, (), _, _| (),
                )
                .absolute()
                .size_0(),
            )
            .child(root)
    }

    /// The terminal handles this press: it belongs to the pane that takes
    /// input now, or to none while a move, a command or a frame is waited for
    /// and while input is held back.
    pub(crate) fn claim_press(&mut self, key: &str) {
        let input = &self.terminal.input;
        let pane = input
            .destination
            .clone()
            .filter(|_| input.held_until_tap().is_none() && !input.holds_size());
        self.actions.pressed.entry(key.to_owned()).or_default().pane = pane;
    }

    /// Whether this key went down while no pane, or another pane, popup or
    /// host, took input. A key without a known press (an IME took it) is not
    /// held back.
    pub(crate) fn pressed_elsewhere(&self, event: &KeyDownEvent) -> bool {
        let press = self.actions.pressed.get(&event.keystroke.key);
        press.is_some_and(|press| self.is_elsewhere(press))
    }

    /// Whether UIKit types `text` on for such a key. Only while a key is
    /// really down: a release can be lost, and the software keyboard types
    /// the same letter without a press.
    pub(crate) fn typed_on_elsewhere(&self, text: &str, window: &Window) -> bool {
        let input = &self.terminal.input;
        input.destination.is_some()
            && input.composition.marked.is_none()
            && self
                .actions
                .pressed
                .values()
                .any(|press| press.text.as_deref() == Some(text) && self.is_elsewhere(press))
            && oldest_hold(window.window_handle()).is_some()
    }

    fn is_elsewhere(&self, press: &Press) -> bool {
        let here = self.terminal.input.destination.as_ref();
        match &press.pane {
            Some(pane) => here.is_some_and(|here| !pane.same_target(here)),
            None => true,
        }
    }
}

#[cfg(test)]
#[path = "held_press_tests.rs"]
mod tests;
