use super::*;

fn scan(pieces: &[&[u8]]) -> Vec<String> {
    let mut scanner = Scanner::default();
    let mut found = Vec::new();
    for piece in pieces {
        scanner.feed(piece, |text| found.push(text));
    }
    found
}

fn one(bytes: &[u8]) -> Vec<String> {
    scan(&[bytes])
}

#[test]
fn a_copy_is_found_at_every_split_position() {
    let output: &[u8] =
        b"\x1b[1mls\x1b]0;title\x07\x1b]52;c;aGVsbG8=\x07mid\x1b]52;;5Lmf5LiN\x1b\\\x1b[0m$ ";
    let expected = ["hello", "\u{4e5f}\u{4e0d}"];
    for first in 0..=output.len() {
        for second in first..=output.len() {
            assert_eq!(
                scan(&[&output[..first], &output[first..second], &output[second..]]),
                expected,
                "split at {first} and {second}"
            );
        }
    }
    let bytes = output.chunks(1).collect::<Vec<_>>();
    assert_eq!(scan(&bytes), expected, "one byte at a time");
}

#[test]
fn only_a_write_to_the_clipboard_copies() {
    for selection in ["", "c", "pc", "cs0", "c7"] {
        let write = format!("\x1b]52;{selection};aGk=\x07");
        assert_eq!(one(write.as_bytes()), ["hi"], "{selection:?}");
    }
    for selection in ["p", "s", "q", "0", "ps", "x", "cx", "ccccccccccccc"] {
        let write = format!("\x1b]52;{selection};aGk=\x07");
        assert!(one(write.as_bytes()).is_empty(), "{selection:?}");
    }
}

#[test]
fn reads_clears_and_nonsense_copy_nothing() {
    for output in [
        "\x1b]52;c;?\x07",         // a read
        "\x1b]52;c;\x07",          // a clear
        "\x1b]52;c;aGk\u{e9}\x07", // not base64
        "\x1b]52;c;/w==\x07",      // not UTF-8
        "\x1b]52;aGk=\x07",        // no selection
        "\x1b]520;c;aGk=\x07",     // another code
        "\x1b]5;52;c;aGk=\x07",
        "]52;c;aGk=\x07", // no escape
    ] {
        assert!(one(output.as_bytes()).is_empty(), "{output:?}");
    }
}

#[test]
fn an_aborted_write_copies_nothing_and_the_next_one_works() {
    for abort in ["\x18", "\x1a", "\x1b[m", "\x1b", "\x1bc", "\x1b]0;t\x07"] {
        let output = format!("\x1b]52;c;aGVs{abort}\x1b]52;c;aGk=\x07");
        assert_eq!(one(output.as_bytes()), ["hi"], "{abort:?}");
        let output = format!("\x1b]52;c;aGVs{abort}bG8=\x07");
        assert!(one(output.as_bytes()).is_empty(), "{abort:?}");
    }
    for start in ["\x1b]52;c\x18", "\x1b]52;c", "\x1b]52;", "\x1b]5", "\x1b]"] {
        let output = format!("{start}\x1b]52;c;aGk=\x07");
        assert_eq!(one(output.as_bytes()), ["hi"], "{start:?}");
    }
}

#[test]
fn line_breaks_in_the_payload_are_ignored() {
    assert_eq!(one(b"\x1b]52;c;aGVs\r\nbG8=\r\n\x07"), ["hello"]);
}

#[test]
fn a_write_wrapped_for_tmux_is_found() {
    assert_eq!(one(b"\x1bPtmux;\x1b\x1b]52;c;aGk=\x07\x1b\\"), ["hi"]);
}

#[test]
fn the_largest_text_copies_and_a_longer_one_is_let_go() {
    let largest = "AAAA".repeat(osc52::MAX_TEXT_BYTES / 3);
    let output = format!("\x1b]52;c;{largest}\x07");
    assert_eq!(
        one(output.as_bytes())
            .iter()
            .map(String::len)
            .collect::<Vec<_>>(),
        [osc52::MAX_TEXT_BYTES / 3 * 3]
    );
    let output = format!("\x1b]52;c;{largest}AAAAAAAAAAAA\x07\x1b]52;c;aGk=\x07");
    assert_eq!(one(output.as_bytes()), ["hi"]);
}

#[test]
fn a_write_that_never_ends_holds_a_bounded_amount() {
    let mut scanner = Scanner::default();
    let mut found = Vec::new();
    scanner.feed(b"\x1b]52;c;", |text| found.push(text));
    let piece = [b'A'; 64 << 10];
    let mut most = 0;
    for _ in 0..256 {
        scanner.feed(&piece, |text| found.push(text));
        most = most.max(scanner.held());
    }
    assert!(most <= 2 * MAX_ENCODED, "{most} bytes held");
    assert_eq!(scanner.held(), 0, "given up once over the limit");
    scanner.feed(b"\x1b]52;c;aGk=\x07", |text| found.push(text));
    assert_eq!(found, ["hi"]);
}

/// Whether a program asked for the clipboard in `pieces`, and nothing copied.
fn asked(pieces: &[&[u8]]) -> bool {
    let mut scanner = Scanner::default();
    let mut asked = false;
    for piece in pieces {
        scanner.feed(piece, |text| panic!("copied {text:?}"));
        asked |= scanner.take_asked();
        assert!(!scanner.take_asked(), "one request counted twice");
    }
    asked
}

#[test]
fn issue_373_a_read_is_noted_at_every_split_and_only_when_whole() {
    for output in [
        "ls\x1b]52;c;?\x07$ ",
        "ls\x1b]52;pc;?\x1b\\$ ",
        "\x1b]52;;?\x07",
    ] {
        let output = output.as_bytes();
        for split in 0..=output.len() {
            assert!(asked(&[&output[..split], &output[split..]]), "at {split}");
        }
    }
    for output in [
        "\x1b]52;p;?\x07", // the primary selection
        "\x1b]52;s0;?\x07",
        "\x1b]52;x;?\x07",
        "\x1b]52;c;??\x07",
        "\x1b]52;c;?aGk\x07",
        "\x1b]52;c;?\x18\x07", // cancelled
        "\x1b]52;c;?\x1b[0m\x07",
        "\x1b]52;c;?", // never ended
        "\x1b]52;?\x07",
        "\x1b]53;c;?\x07",
        "52;c;?\x07",
    ] {
        assert!(!asked(&[output.as_bytes()]), "{output:?}");
    }
}
