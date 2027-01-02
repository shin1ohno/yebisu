//! Shift-Return for an agent. A program that asked for the kitty keyboard
//! protocol is told of Shift, but in the older encoding Return has no Shift:
//! the agent would get a plain Return and send a message that is half
//! written (herdr-app #1454). It gets what the official app writes then,
//! xterm's `CSI 27;2;13~`. A shell does not know that and would type the end
//! of it, so everywhere but at an agent Shift-Return stays Return.
//!
//! Only the terminal's encoder knows which protocol the program asked for,
//! at the moment it writes. So the key goes there in a form that it writes
//! right for both (`shift_return_tests.rs` holds the pinned one to it).
use sheprd_client::protocol::{ClientKeyCode, ClientPaneInputEvent};

const SHIFT: u8 = 1;
/// Shift and Return as xterm's modifyOtherKeys writes them.
const WITH_SHIFT: &str = "\x1b[27;2;13~";
/// A bit that names no modifier: with it the kitty encoder writes a key and
/// not its text, and leaves the bit out.
const NO_TEXT: u8 = 1 << 6;

/// `event` as the encoder takes it for a pane where an agent is in front.
pub(super) fn for_agent(event: ClientPaneInputEvent) -> ClientPaneInputEvent {
    match event {
        ClientPaneInputEvent::Key {
            code: ClientKeyCode::Enter,
            modifiers: SHIFT,
            kind,
            repeat_count,
            shifted_codepoint,
            tracks_release,
            physical_key_id,
            windows_record,
            ..
        } => ClientPaneInputEvent::Key {
            code: ClientKeyCode::Char('\r'),
            modifiers: SHIFT | NO_TEXT,
            generated_text: Some(WITH_SHIFT.into()),
            kind,
            repeat_count,
            shifted_codepoint,
            tracks_release,
            physical_key_id,
            windows_record,
        },
        event => event,
    }
}

#[cfg(test)]
#[path = "shift_return_tests.rs"]
mod tests;
