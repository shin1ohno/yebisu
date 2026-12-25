//! Reports about hardware keyboards and input methods: which event each key
//! becomes, and below, what a peer receives when a window gets the key.
//! Synthetic events: a device still decides what UIKit itself delivers.
use super::*;

#[path = "hardware/command_chords.rs"]
mod command_chords;
#[path = "hardware/command_table.rs"]
mod command_table;
#[path = "hardware/composed_text.rs"]
mod composed_text;
#[path = "hardware/control_v.rs"]
mod control_v;
#[path = "hardware/file_paste.rs"]
mod file_paste;
#[path = "hardware/full_screen_chord.rs"]
mod full_screen_chord;
#[path = "hardware/hangul.rs"]
mod hangul;
#[path = "hardware/held_backspace.rs"]
mod held_backspace;
#[path = "hardware/left_to_ime.rs"]
mod left_to_ime;
#[path = "hardware/middle_click.rs"]
mod middle_click;
#[path = "hardware/paste_behind_resize.rs"]
mod paste_behind_resize;
#[path = "hardware/paste_table.rs"]
mod paste_table;
#[path = "hardware/popup_target.rs"]
mod popup_target;
#[path = "hardware/waiting.rs"]
mod waiting;
#[path = "hardware/window.rs"]
mod window;

fn code_and_modifiers(event: Option<GeneratedInput>) -> (ClientKeyCode, u8) {
    match event.map(|input| input.event) {
        Some(ClientPaneInputEvent::Key {
            code,
            modifiers,
            kind: ClientKeyKind::Press,
            repeat_count: 1,
            ..
        }) => (code, modifiers),
        other => panic!("not one key press: {other:?}"),
    }
}

/// #1972: no on-screen key band is needed for these.
#[test]
fn issue_1972_navigation_and_function_keys_reach_the_pane() {
    use ClientKeyCode::*;
    let mut keys = vec![
        ("home", Home, 0),
        ("end", End, 0),
        ("pageup", PageUp, 0),
        ("pagedown", PageDown, 0),
        ("delete", Delete, 0),
        ("ctrl-home", Home, CONTROL),
        ("alt-left", Left, ALT),
        ("shift-pageup", PageUp, SHIFT),
        ("ctrl-alt-f5", F(5), CONTROL | ALT),
    ];
    let functions = [
        "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
    ];
    keys.extend(
        functions
            .into_iter()
            .zip(1..)
            .map(|(name, n)| (name, F(n), 0)),
    );
    for (name, code, modifiers) in keys {
        let sent = ready().key_down(&key(name, false), false);
        assert_eq!(code_and_modifiers(sent), (code, modifiers), "{name}");
    }
}

/// #1941: Claude Code's undo reads `ESC[95;5u` or 0x1F, never `ESC[45;6u`.
/// herdr-uikit names Control-Shift-hyphen `_` with Control alone.
#[test]
fn issue_1941_control_underscore_is_an_undo_claude_code_accepts() {
    let sent = ready()
        .key_down(&key("ctrl-_", false), false)
        .unwrap_or_else(|| panic!("ctrl-_ was not sent"));
    let bytes = |mode: &[u8]| {
        let size = sheprd_terminal::Size::new(80, 24).unwrap_or_else(|e| panic!("size: {e}"));
        let mut emulator = sheprd_terminal::Emulator::new(size, 0);
        emulator.feed(mode);
        emulator.encode(&sent.event)
    };
    let kitty = bytes(b"\x1b[>5u");
    assert!(
        kitty == b"\x1b[95;5u" || kitty == b"\x1b[45:95;6u",
        "{:?}",
        String::from_utf8_lossy(&kitty)
    );
    assert_eq!(bytes(b""), [0x1f]);
}

/// #1356: the emoji picker's and full screen's chords are the system's,
/// whatever Command key means to the terminal.
#[test]
fn issue_1356_system_chords_are_left_to_the_system() {
    for command_control in [false, true] {
        let mut input = ready();
        input.options.command_control = command_control;
        for name in ["ctrl-cmd-space", "ctrl-cmd-f"] {
            assert_eq!(input.key_down(&key(name, false), false), None, "{name}");
        }
        assert_eq!(
            input.commit("😀").map(|input| input.event),
            Some(ClientPaneInputEvent::TextCommit("😀".into()))
        );
    }
    let mut input = ready();
    input.options.command_control = true;
    let sent = input.key_down(&key("cmd-c", false), false);
    assert_eq!(
        code_and_modifiers(sent),
        (ClientKeyCode::Char('c'), CONTROL)
    );
}

/// #4: a marked Control-Alt press with a character is AltGr typing.
#[test]
fn issue_4_an_alt_gr_character_is_not_claimed_as_a_chord() {
    let mut event = key("ctrl-alt-q", false);
    event.keystroke.key_char = Some("@".into());
    event.prefer_character_input = true;
    for option_alt in [false, true] {
        assert_eq!(crate::terminal::key_input(&event, option_alt), None);
    }
    event.prefer_character_input = false;
    assert!(crate::terminal::key_input(&event, false).is_some());
}

/// `events`' text commits as one text: two commits are joined on their way
/// when the connection is busy, and are the same text to the program.
fn committed(events: Vec<ClientPaneInputEvent>) -> String {
    events
        .into_iter()
        .map(|event| match event {
            ClientPaneInputEvent::TextCommit(text) => text,
            other => panic!("not text: {other:?}"),
        })
        .collect()
}
