//! Against the encoder the app uses, and against bytes nobody meant to send.
use super::super::chord::semantic;
use super::*;
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
use sheprd_terminal::{Modes, input::encode};

fn press(code: ClientKeyCode, modifiers: u8, kind: ClientKeyKind) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code,
        modifiers,
        kind,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    }
}

fn text(text: &str) -> Received {
    Received::Text(text.to_owned())
}
fn down(chord: &str) -> Received {
    key(chord.to_owned(), KeyPhase::Down)
}
fn read(bytes: &[u8]) -> Vec<Received> {
    feed(&mut Decoder::default(), bytes, true)
}
/// The inputs by name; `every_input_keeps_its_bytes` is about the bytes.
fn feed(decoder: &mut Decoder, bytes: &[u8], reports: bool) -> Vec<Received> {
    let found = decoder.feed(bytes, reports).into_iter();
    found.map(|(what, _)| what).collect()
}

/// Every key yebisu can send (`terminal::key_code`).
fn codes() -> Vec<ClientKeyCode> {
    use ClientKeyCode::*;
    let mut codes = vec![
        Backspace, Enter, Left, Right, Up, Down, Home, End, PageUp, PageDown, Tab, Delete, Insert,
        Esc,
    ];
    codes.extend((1..=20).map(F));
    codes.extend("abcxyz019[]\\/-=.,;' ".chars().map(Char));
    codes
}

#[test]
fn every_reported_key_reads_back_with_its_phase() {
    // What `keys` asks for: disambiguate, event types, all keys.
    let modes = Modes {
        kitty_keyboard: 11,
        ..Modes::default()
    };
    for code in codes() {
        for modifiers in 0..8 {
            for kind in [
                ClientKeyKind::Press,
                ClientKeyKind::Repeat,
                ClientKeyKind::Release,
            ] {
                let event = press(code.clone(), modifiers, kind);
                let bytes = encode(&event, &modes);
                assert_eq!(read(&bytes), semantic(&event), "{event:?} as {bytes:02x?}");
            }
        }
    }
}

#[test]
fn legacy_keys_read_back_or_share_a_byte_with_the_key_they_are_called() {
    for app_cursor in [false, true] {
        let modes = Modes {
            app_cursor,
            ..Modes::default()
        };
        for code in codes() {
            for modifiers in 0..8 {
                let event = press(code.clone(), modifiers, ClientKeyKind::Press);
                let bytes = encode(&event, &modes);
                let found = read(&bytes);
                assert_eq!(found.len(), 1, "{event:?} as {bytes:02x?}");
                if found == semantic(&event) {
                    continue;
                }
                // The encoding has one spelling for both keys. Nothing else
                // may read differently, and nothing may be unknown.
                let named = match &found[0] {
                    Received::Text(text) => {
                        let ClientKeyCode::Char(c) = code else {
                            panic!("{event:?} became the text {text:?}");
                        };
                        // Ctrl-0 has no control byte: the 0 goes alone.
                        assert_eq!(modifiers & ALT, 0, "{event:?}");
                        assert_eq!(text.to_lowercase(), c.to_string());
                        continue;
                    }
                    Received::Key { chord, .. } => chord.clone(),
                    other => panic!("{event:?} read as {other:?}"),
                };
                let twin = [semantic(&event)]
                    .iter()
                    .flatten()
                    .find_map(|what| match what {
                        Received::Key { chord, .. } => Some(chord.clone()),
                        _ => None,
                    })
                    .unwrap_or_default();
                let lost_shift = twin.replace("shift-", "") == named.replace("shift-", "");
                let control = modifiers & CONTROL != 0;
                let ends = |chord: &str| chord.ends_with("backspace") || chord.ends_with("enter");
                assert!(
                    lost_shift || control || ends(&twin),
                    "{twin} read as {named}"
                );
            }
        }
    }
}

#[test]
fn the_usual_keys_have_the_names_a_catalog_uses() {
    for (bytes, chord) in [
        (&b"\x03"[..], "ctrl-c"),
        (b"\x04", "ctrl-d"),
        (b"\r", "enter"),
        (b"\t", "tab"),
        (b"\x7f", "backspace"),
        (b"\x1b", "escape"),
        (b"\0", "ctrl-space"),
        (b"\x1b[A", "up"),
        (b"\x1bOB", "down"),
        (b"\x1b[1;2C", "shift-right"),
        (b"\x1b[1;5D", "ctrl-left"),
        (b"\x1b[3~", "delete"),
        (b"\x1b[Z", "shift-tab"),
        (b"\x1b[13;2u", "shift-enter"),
        (b"\x1bb", "alt-b"),
        (b"\x1bB", "alt-shift-b"),
        (b"\x1b\r", "alt-enter"),
        (b"\x1b[24~", "f12"),
        (b"\x1bOP", "f1"),
    ] {
        assert_eq!(read(bytes), [down(chord)], "{bytes:02x?}");
    }
    assert_eq!(
        read(b"\x1b[1;1:2A"),
        [key("up".into(), KeyPhase::Repeat)],
        "a repeat"
    );
    assert_eq!(
        read(b"\x1b[99;5:3u"),
        [key("ctrl-c".into(), KeyPhase::Up)],
        "a release"
    );
}

/// A program that asked for no reports would show their bytes, so none of
/// them may count as a key; everything the app sends without them does.
#[test]
fn a_report_is_a_key_only_where_one_was_asked_for() {
    let plain = |bytes: &[u8]| feed(&mut Decoder::default(), bytes, false);
    for bytes in [
        &b"\x1b[99;5u"[..],
        b"\x1b[99;5:3u",
        b"\x1b[13;2u",
        b"\x1b[1;1:2A",
        b"\x1b[3;1:3~",
    ] {
        assert_eq!(plain(bytes), [raw(bytes)], "{bytes:02x?}");
        assert!(matches!(read(bytes)[..], [Received::Key { .. }]));
    }
    for code in codes() {
        for modifiers in 0..8 {
            let event = press(code.clone(), modifiers, ClientKeyKind::Press);
            let bytes = encode(&event, &Modes::default());
            assert_eq!(plain(&bytes), read(&bytes), "{event:?}");
        }
    }
}

#[test]
fn one_frame_is_one_text_and_two_frames_are_two() {
    let mut decoder = Decoder::default();
    assert_eq!(
        feed(&mut decoder, "かな漢字".as_bytes(), true),
        [text("かな漢字")]
    );
    assert_eq!(feed(&mut decoder, b"a", true), [text("a")]);
    assert_eq!(feed(&mut decoder, b"a", true), [text("a")]);
    assert_eq!(
        feed(&mut decoder, "a👩\u{200d}💻\rb".as_bytes(), true),
        [text("a👩\u{200d}💻"), down("enter"), text("b")]
    );
    assert_eq!(decoder.finish(), None);
}

#[test]
fn a_paste_is_one_input_whatever_it_holds_and_however_it_is_cut() {
    let paste = "一行目\n\x1b二行目\t<x>";
    let frame = format!("\x1b[200~{paste}\x1b[201~").into_bytes();
    let whole = [Received::Paste(paste.to_owned()), text("after")];
    let all = [&frame[..], b"after"].concat();
    assert_eq!(read(&all), whole);
    // Cut anywhere behind the opening sequence, which is never cut.
    for cut in PASTE_START.len()..all.len() - "after".len() {
        let mut decoder = Decoder::default();
        let mut found = feed(&mut decoder, &all[..cut], true);
        found.extend(feed(&mut decoder, &all[cut..], true));
        assert_eq!(found, whole, "cut at {cut}");
        assert_eq!(decoder.finish(), None);
    }
    // The end never came: the bytes still show.
    let mut decoder = Decoder::default();
    assert!(decoder.feed(b"\x1b[200~ab", true).is_empty());
    let open = b"\x1b[200~ab";
    assert_eq!(decoder.finish(), Some((raw(open), open.to_vec())));
}

#[test]
fn what_has_no_name_is_kept_as_bytes() {
    for bytes in [
        &b"\x1b[<64;10;5M"[..],
        b"\x1b[M !!",
        b"\x1b[I",
        b"\x1b[99z",
        b"\x1b[57358u",
        b"\xff",
        b"\xe3\x81",
    ] {
        assert_eq!(read(bytes), [raw(bytes)], "{bytes:02x?}");
    }
    let Received::Raw(hex) = raw(&[0xab; 300]) else {
        panic!("raw bytes are Raw");
    };
    assert!(hex.ends_with("abab+44"), "{hex}");
}

/// Nothing is skipped: whatever comes, each step takes at least one byte and
/// names it, and the steps cover the input.
#[test]
fn no_byte_is_ever_left_out() {
    let covers = |bytes: &[u8], reports: bool| {
        let mut rest = bytes;
        while !rest.is_empty() {
            let (what, used) = next(rest, reports);
            assert!((1..=rest.len()).contains(&used), "{bytes:02x?}");
            match &what {
                Received::Text(text) => assert_eq!(text.as_bytes(), &rest[..used]),
                Received::Raw(_) => assert_eq!(what, raw(&rest[..used])),
                Received::Key { chord, .. } => assert!(!chord.is_empty()),
                other => panic!("{other:?} from {bytes:02x?}"),
            }
            rest = &rest[used..];
        }
    };
    let covered = |bytes: &[u8]| {
        covers(bytes, true);
        covers(bytes, false);
    };
    for one in 0..=255 {
        covered(&[one]);
        for other in 0..=255 {
            covered(&[one, other]);
            covered(&[ESC, one, other]);
            covered(&[ESC, b'[', one, other]);
            covered(&[ESC, b'O', one, other]);
        }
    }
    // Longer runs of the bytes that matter, from a fixed sequence.
    let alphabet = b"\x1b\x1b[[O;:0129~uMAZ<? a\x7f\r\0\x9b\xe3\x81\x82\xf0\x9f\x98\x80";
    let mut state = 0x2545_f491_u32;
    for _ in 0..20_000 {
        let mut bytes = Vec::new();
        for _ in 0..12 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bytes.push(alphabet[(state >> 16) as usize % alphabet.len()]);
        }
        covered(&bytes);
        // And through `feed`: input is always some event, now or at the end,
        // and the events together are the bytes that came.
        let mut decoder = Decoder::default();
        let mut found = decoder.feed(&bytes, true);
        found.extend(decoder.finish());
        let came: Vec<u8> = found.into_iter().flat_map(|(_, bytes)| bytes).collect();
        assert_eq!(came, bytes);
    }
}

#[test]
fn every_input_keeps_its_bytes() {
    let all = "ab\x1b[13;5u\r\x1b[200~x\ny\x1b[201~".as_bytes();
    let found = Decoder::default().feed(all, true);
    let bytes: Vec<&[u8]> = found.iter().map(|(_, bytes)| bytes.as_slice()).collect();
    assert_eq!(
        bytes,
        [&b"ab"[..], b"\x1b[13;5u", b"\r", b"\x1b[200~x\ny\x1b[201~"]
    );
}
