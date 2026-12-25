use super::*;

/// What the scanner makes of `pieces`, with text and bodies joined: how they
/// were cut must not matter.
fn events(pieces: &[&[u8]]) -> Vec<(char, Vec<u8>)> {
    let mut scanner = Scanner::default();
    let mut events: Vec<(char, Vec<u8>)> = Vec::new();
    for piece in pieces {
        scanner.feed(piece, |event| {
            let (kind, bytes) = match event {
                Event::Text(text) => ('t', text),
                Event::Body(body) => ('b', body),
                Event::Begin => ('(', &b""[..]),
                Event::End => (')', &b""[..]),
                Event::Abort => ('x', &b""[..]),
                Event::Sync(true) => ('S', &b""[..]),
                Event::Sync(false) => ('s', &b""[..]),
                Event::Origin(true) => ('O', &b""[..]),
                Event::Origin(false) => ('o', &b""[..]),
                Event::Reset => ('r', &b""[..]),
            };
            match events.last_mut() {
                Some((last, joined)) if *last == kind && "tb".contains(kind) => {
                    joined.extend_from_slice(bytes);
                }
                _ => events.push((kind, bytes.to_vec())),
            }
        });
        assert!(scanner.held() <= MAX_HELD);
    }
    events
}

fn kinds(bytes: &[u8]) -> (String, String) {
    let events = events(&[bytes]);
    let text = events.iter().filter(|(kind, _)| *kind == 't');
    let text = text.flat_map(|(_, text)| text.clone()).collect::<Vec<_>>();
    (
        events.iter().map(|(kind, _)| *kind).collect(),
        String::from_utf8_lossy(&text).into_owned(),
    )
}

#[test]
fn f39_a_picture_is_read_the_same_however_the_output_is_cut() {
    let output = b"one\x1b[31m\x1b_Ga=T,m=1;AAAA\x1b\\two\x1b[?2026h\x1b_Gm=0;BBBB\x1b\\\
        \x1b[?2026l\x1b[?25;6h\x1b]0;title\x07\x1bc\x1b\x1b_Gq;\x1b[1mthree";
    let whole = events(&[output]);
    let kinds: String = whole.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(kinds, "t(b)tS(b)stOtrt(bxt");
    for at in 0..=output.len() {
        let (left, right) = output.split_at(at);
        assert_eq!(events(&[left, right]), whole, "cut at {at}");
        for second in at..=output.len() {
            let pieces = [left, &output[at..second], &output[second..]];
            assert_eq!(events(&pieces), whole, "cut at {at} and {second}");
        }
    }
    let bytes: Vec<&[u8]> = output.chunks(1).collect();
    assert_eq!(events(&bytes), whole);
}

#[test]
fn f39_other_sequences_pass_unchanged() {
    for output in [
        &b"\x1b[?25h\x1b[?2027h\x1b[2026h\x1b[?2026$p"[..],
        b"\x1b_other\x1b\\\x1bP+q\x1b\\\x1b]52;c;aGk=\x07",
        b"\x1b[?1;2;3;4;5;7;8;9;10;11;12;13;14;15;16;17h",
        b"\xe6\x97\xa5\xe6\x9c\xac \x18\x1a\x1b\x1b\x1b[A",
    ] {
        assert_eq!(events(&[output]), [('t', output.to_vec())]);
    }
}

#[test]
fn f39_a_cut_off_picture_leaks_nothing_and_swallows_nothing_after_it() {
    // Another sequence, a cancel, and a second picture inside the first.
    assert_eq!(
        kinds(b"\x1b_Ga=T;AAAA\x1b[1mafter"),
        ("(bxt".into(), "\x1b[1mafter".into())
    );
    assert_eq!(
        kinds(b"\x1b_Ga=T;AAAA\x18after"),
        ("(bxt".into(), "after".into())
    );
    assert_eq!(
        kinds(b"\x1b_Ga=T;AA\x1b_Ga=p;\x1b\\after"),
        ("(bx(b)t".into(), "after".into())
    );
    // An endless mode list is let go.
    let long = [b"\x1b[?".as_slice(), &[b'1'; 100], b"h"].concat();
    let bytes: Vec<&[u8]> = long.chunks(1).collect();
    assert_eq!(events(&bytes), [('t', long.clone())]);
}

/// Read in two parts, the pinned parser takes the letter after such a
/// character for a part of it.
#[test]
fn f39_a_character_cut_by_a_read_costs_no_letter() {
    use sheprd_terminal::{Emulator, Size};
    let text = "\u{301}a\u{308} caf\u{e9} \u{43f} \u{440} \u{65e5}x\u{672c} \u{1f600}y\u{e9}";
    let screen = |pieces: &[&[u8]]| {
        let size = Size::new(40, 2).unwrap_or_else(|e| panic!("size: {e}"));
        let mut emulator = Emulator::new(size, 0);
        let mut scanner = Scanner::default();
        for piece in pieces {
            scanner.feed(piece, |event| {
                if let Event::Text(text) = event {
                    emulator.feed(text);
                }
            });
        }
        emulator.frame()
    };
    let output = [text.as_bytes(), b"."].concat();
    let whole = screen(&[&output]);
    for at in 0..=output.len() {
        let (left, right) = output.split_at(at);
        assert!(screen(&[left, right]) == whole, "cut at {at}");
    }
    let bytes: Vec<&[u8]> = output.chunks(1).collect();
    assert!(screen(&bytes) == whole);
    // Bytes that are no character pass all the same.
    for broken in [
        &b"\xc3a\xe3\x81b"[..],
        b"\xc3\xc3\xc3.",
        b"\xf0\x9f\x1b[m.",
        b"\xff\xc0.",
    ] {
        for at in 0..=broken.len() {
            let (left, right) = broken.split_at(at);
            assert_eq!(events(&[left, right]), [('t', broken.to_vec())], "{at}");
        }
    }
}
