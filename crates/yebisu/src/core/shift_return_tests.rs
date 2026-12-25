//! What the pinned encoder writes for Shift-Return, in each protocol.
use super::*;
use sheprd_backend::Size;
use sheprd_client::protocol::ClientKeyKind;
use sheprd_terminal::Emulator;

fn key(modifiers: u8, kind: ClientKeyKind) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code: ClientKeyCode::Enter,
        modifiers,
        kind,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: true,
        physical_key_id: None,
        windows_record: None,
    }
}

/// What a program that wrote `asked` gets for a press, a repeat and the
/// release.
fn written(asked: &str, modifiers: u8) -> Result<String, Box<dyn std::error::Error>> {
    let mut terminal = Emulator::new(Size::new(80, 24)?, 0);
    terminal.feed(asked.as_bytes());
    let kinds = [
        ClientKeyKind::Press,
        ClientKeyKind::Repeat,
        ClientKeyKind::Release,
    ];
    let bytes = kinds.map(|kind| terminal.encode(&for_agent(key(modifiers, kind))));
    Ok(bytes
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .join("|"))
}

#[test]
fn issue_1454_an_agent_reads_shift_in_every_key_protocol() -> Result<(), Box<dyn std::error::Error>>
{
    let legacy = "\x1b[27;2;13~|\x1b[27;2;13~|";
    let kitty = "\x1b[13;2u|\x1b[13;2u|";
    let events = "\x1b[13;2u|\x1b[13;2:2u|\x1b[13;2:3u";
    for (asked, expected) in [
        ("", legacy),
        // Line feed mode, and the protocol asked for and given back.
        ("\x1b[20h", legacy),
        ("\x1b[>1u\x1b[<u", legacy),
        ("\x1b[>1u", kitty),
        ("\x1b[>5u", kitty),
        ("\x1b[>3u", events),
        ("\x1b[>11u", events),
        ("\x1b[>31u", events),
    ] {
        assert_eq!(written(asked, SHIFT)?, expected, "{asked:?}");
    }
    Ok(())
}

/// Return alone, and with Option or Control, are as they were.
#[test]
fn only_shift_alone_is_written_anew() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(written("", 0)?, "\r|\r|");
    assert_eq!(written("", 4)?, "\x1b\r|\x1b\r|");
    assert_eq!(written("", 5)?, "\x1b\r|\x1b\r|");
    for modifiers in [0, 2, 3, 4, 5, 6] {
        let event = key(modifiers, ClientKeyKind::Press);
        assert_eq!(for_agent(event.clone()), event);
    }
    Ok(())
}
