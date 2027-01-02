//! How a key is spelled in a record: GPUI's key names and modifier order
//! (`ctrl-alt-cmd-shift-key`), so a receipt reads like the key press it came
//! from. Herdr 1 sends keys as such; `decode` finds them in Herdr 2's bytes.
use sheprd_client::protocol::{
    ClientKeyCode, ClientKeyKind, ClientMouseButton, ClientMouseKind, ClientMousePosition,
    ClientPaneInputEvent,
};
use yebisu_check::event::{KeyPhase, Received};

// The modifier bits of `ClientPaneInputEvent`.
// keep-sorted start
pub(super) const ALT: u8 = 1 << 2;
pub(super) const CONTROL: u8 = 1 << 1;
pub(super) const HYPER: u8 = 1 << 4;
pub(super) const META: u8 = 1 << 5;
pub(super) const SHIFT: u8 = 1;
pub(super) const SUPER: u8 = 1 << 3;
// keep-sorted end

/// Longer unknown input is cut here: the record needs to show that it came,
/// not all of it.
const HEX_BYTES: usize = 256;

pub(super) fn chord(modifiers: u8, key: &str) -> String {
    let mut spelled = String::new();
    for (bit, name) in [
        (CONTROL, "ctrl-"),
        (ALT, "alt-"),
        (SUPER, "cmd-"),
        (HYPER, "hyper-"),
        (META, "meta-"),
        (SHIFT, "shift-"),
    ] {
        if modifiers & bit != 0 {
            spelled.push_str(name);
        }
    }
    spelled.push_str(key);
    spelled
}

/// The key a character belongs to: a capital is its letter with Shift.
pub(super) fn character(c: char, modifiers: u8) -> String {
    match c {
        ' ' => chord(modifiers, "space"),
        c if c.is_ascii_uppercase() => chord(
            modifiers | SHIFT,
            c.to_ascii_lowercase().encode_utf8(&mut [0; 4]),
        ),
        c => chord(modifiers, c.encode_utf8(&mut [0; 4])),
    }
}

pub(super) fn key(chord: String, phase: KeyPhase) -> Received {
    Received::Key { chord, phase }
}

pub(super) fn raw(bytes: &[u8]) -> Received {
    Received::Raw(hex(bytes))
}

/// `bytes` in hex, with the count of what was cut.
pub(super) fn hex(bytes: &[u8]) -> String {
    let shown = &bytes[..bytes.len().min(HEX_BYTES)];
    let mut hex: String = shown.iter().map(|byte| format!("{byte:02x}")).collect();
    if shown.len() < bytes.len() {
        hex.push_str(&format!("+{}", bytes.len() - shown.len()));
    }
    hex
}

/// What one Herdr 1 input event is in the record. Never empty.
pub(super) fn semantic(event: &ClientPaneInputEvent) -> Vec<Received> {
    match event {
        ClientPaneInputEvent::TextCommit(text) => vec![Received::Text(text.clone())],
        ClientPaneInputEvent::Paste(text) => vec![Received::Paste(text.clone())],
        ClientPaneInputEvent::Mouse {
            kind,
            position,
            modifiers,
            ..
        } => vec![raw(&mouse(*kind, *position, *modifiers))],
        ClientPaneInputEvent::Key {
            code,
            modifiers,
            kind,
            repeat_count,
            ..
        } => {
            let spelled = code_name(code, *modifiers);
            let phase = match kind {
                ClientKeyKind::Press => KeyPhase::Down,
                ClientKeyKind::Repeat => KeyPhase::Repeat,
                ClientKeyKind::Release => KeyPhase::Up,
            };
            let mut keys = vec![key(spelled.clone(), phase)];
            // One event can stand for several repeats.
            keys.extend((1..*repeat_count).map(|_| key(spelled.clone(), KeyPhase::Repeat)));
            keys
        }
    }
}

fn code_name(code: &ClientKeyCode, modifiers: u8) -> String {
    let name = match code {
        ClientKeyCode::Backspace => "backspace",
        ClientKeyCode::Enter => "enter",
        ClientKeyCode::Left => "left",
        ClientKeyCode::Right => "right",
        ClientKeyCode::Up => "up",
        ClientKeyCode::Down => "down",
        ClientKeyCode::Home => "home",
        ClientKeyCode::End => "end",
        ClientKeyCode::PageUp => "pageup",
        ClientKeyCode::PageDown => "pagedown",
        ClientKeyCode::Tab => "tab",
        ClientKeyCode::BackTab => return chord(modifiers | SHIFT, "tab"),
        ClientKeyCode::Delete => "delete",
        ClientKeyCode::Insert => "insert",
        ClientKeyCode::Esc => "escape",
        ClientKeyCode::Char(c) => return character(*c, modifiers),
        ClientKeyCode::F(number) => return chord(modifiers, &format!("f{number}")),
        ClientKeyCode::Null => return chord(modifiers | CONTROL, "space"),
    };
    chord(modifiers, name)
}

/// A mouse event as the SGR report a program reads, which is also how it
/// arrives from Herdr 2.
fn mouse(kind: ClientMouseKind, position: ClientMousePosition, modifiers: u8) -> Vec<u8> {
    let button = |button| match button {
        ClientMouseButton::Left => 0,
        ClientMouseButton::Middle => 1,
        ClientMouseButton::Right => 2,
    };
    let code = match kind {
        ClientMouseKind::Down(held) | ClientMouseKind::Up(held) => button(held),
        ClientMouseKind::Drag(held) => 32 + button(held),
        ClientMouseKind::Moved => 35,
        ClientMouseKind::ScrollUp => 64,
        ClientMouseKind::ScrollDown => 65,
        ClientMouseKind::ScrollLeft => 66,
        ClientMouseKind::ScrollRight => 67,
    } + [(SHIFT, 4), (ALT, 8), (CONTROL, 16)]
        .iter()
        .filter(|(bit, _)| modifiers & bit != 0)
        .map(|(_, value)| value)
        .sum::<u32>();
    let (ClientMousePosition::Cell { column, row }
    | ClientMousePosition::Pixels { column, row, .. }) = position;
    let end = if matches!(kind, ClientMouseKind::Up(_)) {
        'm'
    } else {
        'M'
    };
    format!(
        "\x1b[<{code};{};{}{end}",
        u32::from(column) + 1,
        u32::from(row) + 1
    )
    .into_bytes()
}
