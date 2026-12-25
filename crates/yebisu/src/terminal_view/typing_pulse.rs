//! Settings › Input › Typing pulse (issue 1272): the frame of the pane that
//! just took typing brightens for a moment, so with several panes it is clear
//! where the text goes. Off by default. Only typing pulses: a paste, the
//! mouse and what a program prints do not.
//!
//! It keeps a pane id and a time, never a key or a text.
use crate::{
    settings::input_options::Field, terminal::InputTarget, terminal_input::GeneratedInput,
};
use sheprd_client::protocol::{ClientKeyKind, ClientPaneInputEvent};
use std::time::{Duration, Instant};

/// Full strength, then a fade to nothing: under half a second in all.
const HOLD: Duration = Duration::from_millis(100);
const FADE: Duration = Duration::from_millis(300);

/// The stored choice: off is the default and is not written.
pub(crate) const TYPING_PULSE: Field = Field {
    key: "typing_pulse",
    off: "off",
    on: "on",
    default: false,
    get: |values| values.typing_pulse,
    set: |values, on| values.typing_pulse = on,
};

#[derive(Debug, Default)]
pub(crate) struct TypingPulse {
    pub(crate) on: bool,
    last: Option<(String, Instant)>,
    /// Typing the screen has not been asked to draw yet.
    undrawn: bool,
}

/// The pane `input` types into; `None` for anything but typing, and for a
/// popup, which has no frame of its own.
pub(crate) fn typed_pane(input: &GeneratedInput) -> Option<String> {
    let typing = match &input.event {
        ClientPaneInputEvent::TextCommit(_) => true,
        ClientPaneInputEvent::Key { kind, .. } => *kind != ClientKeyKind::Release,
        ClientPaneInputEvent::Paste(_) | ClientPaneInputEvent::Mouse { .. } => false,
    };
    match &input.destination.target {
        InputTarget::Pane(pane) if typing => Some(pane.clone()),
        _ => None,
    }
}

impl TypingPulse {
    /// The terminal accepted typing for `pane`.
    pub(crate) fn typed(&mut self, pane: String, now: Instant) {
        if self.on {
            self.last = Some((pane, now));
            self.undrawn = true;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.last = None;
        self.undrawn = false;
    }

    /// Whether the caller must ask for a frame: once per accepted typing.
    /// From then on the drawing keeps itself going (`strength`).
    pub(crate) fn take_undrawn(&mut self) -> bool {
        std::mem::take(&mut self.undrawn)
    }

    /// How strongly `pane`'s frame is lit at `now`, 0 to 1.
    pub(crate) fn strength(&self, pane: &str, now: Instant) -> f32 {
        let Some((last, at)) = self.last.as_ref().filter(|_| self.on) else {
            return 0.0;
        };
        if last != pane {
            return 0.0;
        }
        let faded = now.saturating_duration_since(*at).saturating_sub(HOLD);
        (1.0 - faded.as_secs_f32() / FADE.as_secs_f32()).max(0.0)
    }
}

/// `edge` with `strength` of `lit` over it.
pub(crate) fn blend(edge: u32, lit: u32, strength: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let from = ((edge >> shift) & 0xff) as f32;
        let to = ((lit >> shift) & 0xff) as f32;
        let channel = from + (to - from) * strength.clamp(0.0, 1.0);
        // Between two 8-bit channels, so the cast cannot truncate.
        color | ((channel.round() as u32) << shift)
    })
}

#[cfg(test)]
#[path = "typing_pulse_tests.rs"]
mod tests;
