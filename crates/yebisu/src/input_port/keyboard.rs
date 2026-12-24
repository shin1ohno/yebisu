//! When UIKit is asked for its text view. Which place gets the text is the
//! core's; this is only about the view being there to give any.
use super::Surface;
use crate::app::Smoke;
use gpui::Window;
use yebisu_input::{Dest, Place};

/// What the last frame showed, to see what changed since.
#[derive(Default)]
pub(super) struct Keyboard {
    covered: Option<Surface>,
    switch: Option<u64>,
}

impl Smoke {
    /// Whether UIKit's text view should be there.
    pub(crate) fn takes_text(&self) -> bool {
        self.input_port.core.place().is_text()
            // No press may meet a gap between two responders.
            || self.hardware_keyboard_attached()
            // The keyboard itself can be what leaves too little room. Without
            // the view it would close, the terminal would fit again and the
            // keyboard would come back, without end (F52, 6bae5a8).
            || (self.shell.fit.too_small.is_some()
                && self.terminal_has_keys()
                && self.terminal.live.link_up())
    }

    /// Asks for the keyboard once when the terminal gets the cursor back
    /// from a surface or after a switch the person asked for: the tap that
    /// did it may have put the keyboard away.
    pub(super) fn settle_keyboard(&mut self, window: &Window) {
        // UIKit gives the view back itself after a field of its own.
        if !window.is_window_active() || self.search_open() || self.rename_open() {
            return;
        }
        let world = self.input_port.core.world();
        let switch = match world.dest {
            Dest::Expected(asked) => Some(asked),
            _ => world.answers,
        };
        let at_terminal = matches!(self.input_port.core.place(), Place::Terminal(_));
        let covered = self.top_surface();
        let last = &mut self.input_port.keyboard;
        let uncovered = match covered {
            Some(_) => std::mem::replace(&mut last.covered, covered),
            None if at_terminal => last.covered.take(),
            None => None,
        };
        let mut reason = None;
        if at_terminal {
            let switched = switch.is_some() && switch != last.switch;
            last.switch = switch;
            reason = uncovered
                .and_then(closed)
                .or(switched.then_some("switch-restore"));
        }
        if reason.is_none()
            && self.takes_text()
            && self.hardware_keyboard_attached()
            && self
                .native_state(window)
                .is_some_and(|native| !native.responder)
        {
            // UIKit took the view away, for an alert or its own Hide key.
            reason = Some("responder-lost");
        }
        if let Some(reason) = reason {
            self.request_terminal_keyboard(window, reason);
        }
    }

    /// Return or Escape in a field that keeps its cursor: the software
    /// keyboard goes down, until a tap or a key. A hardware keyboard keeps
    /// the text view, as there is nothing to lower.
    pub(crate) fn lower_keyboard(&self, window: &Window) {
        if !self.hardware_keyboard_attached() {
            window.dismiss_virtual_keyboard();
        }
    }

    /// Asks UIKit for its text view, as a tap on the terminal does; with a
    /// hardware keyboard no software keyboard appears. Recorded so host
    /// tests and the Simulator checks see the request.
    fn request_terminal_keyboard(&self, window: &Window, reason: &'static str) {
        window.request_virtual_keyboard();
        self.observation
            .record(serde_json::json!({"kind": "keyboard-request", "reason": reason}));
    }
}

/// The reason a closed surface is recorded with; `None` where UIKit gives
/// the view back or nothing took it.
const fn closed(surface: Surface) -> Option<&'static str> {
    match surface {
        Surface::Settings => Some("settings-close"),
        Surface::Hosts
        | Surface::AddHost
        | Surface::DeleteHost
        | Surface::Forward
        | Surface::NewSpace => Some("hosts-close"),
        Surface::Palette => Some("palette-close"),
        Surface::Find => Some("find-close"),
        Surface::Smoke | Surface::Search | Surface::Rename | Surface::Foreign => None,
    }
}
