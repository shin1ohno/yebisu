//! Input events as the app makes them (`upstream/terminal.rs`): printable
//! text is a commit, everything else is a key.

use crate::{Error, Result};
use sheprd_backend::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
use sheprd_terminal::input::{ALT, CONTROL, SHIFT};

pub fn text(text: impl Into<String>) -> ClientPaneInputEvent {
    ClientPaneInputEvent::TextCommit(text.into())
}

pub fn key(code: ClientKeyCode, modifiers: u8) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code,
        modifiers,
        kind: ClientKeyKind::Press,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    }
}

/// `ctrl+a`, `alt+left`, `shift+enter`, `up`, `f5`, `x`.
pub fn parse(name: &str) -> Result<ClientPaneInputEvent> {
    let unknown = || Error::Script(format!("unknown key {name:?}"));
    let mut modifiers = 0;
    let mut rest = name;
    // The last part may be "+" itself.
    while let Some((part, after)) = rest.split_once('+')
        && !part.is_empty()
        && !after.is_empty()
    {
        modifiers |= match part {
            "ctrl" => CONTROL,
            "alt" => ALT,
            "shift" => SHIFT,
            _ => return Err(unknown()),
        };
        rest = after;
    }
    let code = match rest {
        // keep-sorted start
        "backspace" => ClientKeyCode::Backspace,
        "delete" => ClientKeyCode::Delete,
        "down" => ClientKeyCode::Down,
        "end" => ClientKeyCode::End,
        "enter" => ClientKeyCode::Enter,
        "esc" => ClientKeyCode::Esc,
        "home" => ClientKeyCode::Home,
        "insert" => ClientKeyCode::Insert,
        "left" => ClientKeyCode::Left,
        "pagedown" => ClientKeyCode::PageDown,
        "pageup" => ClientKeyCode::PageUp,
        "right" => ClientKeyCode::Right,
        "space" => ClientKeyCode::Char(' '),
        "tab" if modifiers & SHIFT != 0 => ClientKeyCode::BackTab,
        "tab" => ClientKeyCode::Tab,
        "up" => ClientKeyCode::Up,
        // keep-sorted end
        _ => {
            let mut chars = rest.chars();
            match (chars.next(), chars.as_str()) {
                (Some(c), "") => ClientKeyCode::Char(c),
                (Some('f'), number) => ClientKeyCode::F(
                    number
                        .parse()
                        .ok()
                        .filter(|number| (1..=20).contains(number))
                        .ok_or_else(unknown)?,
                ),
                _ => return Err(unknown()),
            }
        }
    };
    Ok(match code {
        // Without Control or Alt the app commits the character as text.
        ClientKeyCode::Char(c) if modifiers & (CONTROL | ALT) == 0 => text(c),
        code => key(code, modifiers),
    })
}

/// Enter and Escape alone end or leave an input line.
pub fn leaves_input(event: &ClientPaneInputEvent) -> bool {
    matches!(
        event,
        ClientPaneInputEvent::Key {
            code: ClientKeyCode::Enter | ClientKeyCode::Esc,
            modifiers: 0,
            ..
        }
    )
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
