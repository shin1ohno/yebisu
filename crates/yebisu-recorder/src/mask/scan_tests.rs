//! Strings and colours, whole and in pieces.

use super::*;

#[derive(Default, Debug, PartialEq)]
struct Heard {
    texts: Vec<(u64, String)>,
    hidden: Vec<(u64, u8, &'static str)>,
}

impl Strings for Heard {
    fn text(&mut self, text: &[u8], at: u64) {
        self.texts
            .push((at, String::from_utf8_lossy(text).into_owned()));
    }
    fn hide(&mut self, range: Range<u64>, with: u8, kind: &'static str) {
        self.hidden.extend(range.map(|at| (at, with, kind)));
    }
}

/// What is heard, the same however the bytes are cut.
fn heard(bytes: &[u8]) -> Heard {
    let mut whole = Heard::default();
    Scanner::default().feed(bytes, 0, &mut whole);
    for cut in 0..bytes.len() {
        let mut parts = Heard::default();
        let mut scanner = Scanner::default();
        scanner.feed(&bytes[..cut], 0, &mut parts);
        scanner.feed(&bytes[cut..], cut as u64, &mut parts);
        assert_eq!(parts, whole, "cut at {cut}");
    }
    whole
}

/// The input with everything hidden that should be.
fn after(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for (at, with, _) in heard(text.as_bytes()).hidden {
        bytes[at as usize] = with;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn titles_and_links_are_texts() {
    let heard = heard(b"a\x1b]0;my title\x07b\x1b]8;id=1;https://x\x1b\\c\x1b[31md\x1b^note\x18e");
    let texts: Vec<_> = heard
        .texts
        .iter()
        .map(|(at, text)| (*at, text.as_str()))
        .collect();
    assert_eq!(
        texts,
        [(3, "0;my title"), (17, "8;id=1;https://x"), (44, "note")]
    );
    assert_eq!(heard.hidden, []);
}

#[test]
fn clipboards_and_pictures_lose_their_content() {
    assert_eq!(after("\x1b]52;c;aGk=\x07x"), "\x1b]52;******\x07x");
    assert_eq!(
        after("\x1b_Ga=T,f=32;AbCd\x1b\\x"),
        "\x1b_Ga=T,f=32;AAAA\x1b\\x"
    );
    assert_eq!(
        after("\x1bP1;1q\"1;1;9;9#0!12~-\x1b\\x"),
        "\x1bP1;1q???????????????\x1b\\x"
    );
    assert_eq!(
        after("\x1b]1337;File=name=eA==:AAbb\x07"),
        "\x1b]1337;File=**************\x07"
    );
    assert_eq!(
        after("\x1bPtmux;\x1b\x1b]52;c;aGk=\x07\x1b\\x"),
        "\x1bPtmux;\x1b\x1b]52;******\x07\x1b\\x"
    );
    // A number is a number, however it is written.
    assert_eq!(after("\x1b]052;c;aGk=\x07"), "\x1b]052;******\x07");
    assert_eq!(after("\x1b]52 ;c;aGk=\x07"), "\x1b]52 ;******\x07");
    assert_eq!(after("\x1b]520;c;aGk=\x07"), "\x1b]520;c;aGk=\x07");
    assert_eq!(after("\x1b];52;aGk=\x07"), "\x1b];52;aGk=\x07");
}

#[test]
fn letters_that_the_screen_shows_as_lines_are_heard() {
    let texts = |text: &str| -> Vec<(u64, String)> { heard(text.as_bytes()).texts };
    let run = |at, text: &str| (at, text.to_owned());
    assert_eq!(
        texts("abcdefghi \x1b(0lqqqqqqqqk ab\x1b(Bplain"),
        [run(13, "lqqqqqqqqk")]
    );
    assert_eq!(
        texts("\x1b)0abcdefghi\x0eabcdefghi\x0fabcdefghi"),
        [run(13, "abcdefghi")]
    );
    assert_eq!(
        texts("\x1b(0abcdefghi\r\n\x1bcabcdefghi "),
        [run(3, "abcdefghi")]
    );
    let mut scanner = Scanner::default();
    let mut heard = Heard::default();
    scanner.feed(b"\x1b(0abcdefgh", 0, &mut heard);
    assert_eq!((scanner.unfinished(), heard.texts.len()), (Some(3), 0));
    scanner.give_up(&mut heard);
    assert_eq!((scanner.unfinished(), heard.texts.len()), (None, 1));
}

#[test]
fn a_string_without_an_end_is_hidden() {
    let mut scanner = Scanner::default();
    let mut heard = Heard::default();
    scanner.feed(b"ab\x1b]2;secr", 100, &mut heard);
    assert_eq!(scanner.unfinished(), Some(104));
    scanner.give_up(&mut heard);
    assert_eq!(scanner.unfinished(), None);
    scanner.feed(b"et\x07z", 110, &mut heard);
    let hidden: Vec<u64> = heard.hidden.iter().map(|(at, _, _)| *at).collect();
    assert_eq!(hidden, (104..112).collect::<Vec<_>>());
    let mut long = Heard::default();
    let mut scanner = Scanner::default();
    scanner.feed(b"\x1b]0;", 0, &mut long);
    scanner.feed(&vec![b'x'; MAX_TEXT + 10], 4, &mut long);
    scanner.feed(b"\x07", 4 + MAX_TEXT as u64 + 10, &mut long);
    assert_eq!((long.hidden.len(), long.texts.len()), (MAX_TEXT + 12, 0));
}

#[test]
fn brightness_follows_the_colours() {
    let mut scanner = Scanner::default();
    let text = "\x1b[47m  \x1b[7m  \x1b[0;48;5;16m  \x1b[48;2;250;250;250;30m  \x1b[4:0m  \x1b[38:2::0:0:0;49m  ";
    scanner.feed(text.as_bytes(), 0, &mut Heard::default());
    let shades: Vec<_> = text
        .match_indices("  ")
        .map(|(at, _)| scanner.shade_at(at as u64))
        .map(|shade| (shade.ink, shade.paper))
        .collect();
    let expected = [
        (true, true),
        (true, true),
        (true, false),
        (false, true),
        (false, true),
        (false, false),
    ];
    assert_eq!(shades, expected);
    assert_eq!(scanner.paper_changes(0..text.len() as u64), 4);
}
