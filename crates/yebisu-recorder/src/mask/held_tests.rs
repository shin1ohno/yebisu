//! Bytes are covered in place, wherever events end.

use super::*;

fn output(text: &[u8]) -> Event {
    Event::Output(text.to_vec())
}

/// Takes an event in that the masker has read.
fn push(held: &mut Held, at: Moment, event: Event) -> u64 {
    let start = held.push(at, event);
    if held.unread().is_some() {
        held.read_next();
    }
    start
}

fn all(held: &mut Held) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some((_, event)) = held.pop() {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    }
    out
}

#[test]
fn covers_keep_length_and_width() {
    let text = "aéパ👩·e\u{301}\u{200b}\u{e0100}█z";
    let mut held = Held::default();
    push(&mut held, Moment(1), output(text.as_bytes()));
    assert!(held.shows(0, "aé"));
    // Marks are not in the text of a cell, but they go with it.
    assert!(held.cover(0, "aéパ👩·e█"));
    assert!(!held.cover(0, "aéパ👩·e█"), "a second time changes nothing");
    assert!(!held.shows(0, "aé"));
    let out = String::from_utf8(all(&mut held)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out, "*·＊\u{1f512}·*\u{34f}\u{200b}\u{e0100}∗z");
    let widths = |text: &str| text.chars().map(|c| c.width()).collect::<Vec<_>>();
    assert_eq!(widths(&out), widths(text));
    assert_eq!(out.len(), text.len());
}

#[test]
fn a_character_cut_between_events_is_covered_whole() {
    let bytes = "xパy".as_bytes();
    for cut in 1..bytes.len() {
        let mut held = Held::default();
        push(&mut held, Moment(1), output(&bytes[..cut]));
        push(&mut held, Moment(2), Event::Turn(1));
        push(&mut held, Moment(3), output(&bytes[cut..]));
        assert!(held.cover(1, "パ"));
        assert_eq!(all(&mut held), "x＊y".as_bytes(), "cut at {cut}");
    }
}

#[test]
fn what_is_released_stays_and_the_rest_is_covered() {
    let mut held = Held::default();
    push(&mut held, Moment(1), output(b"key: ab"));
    push(&mut held, Moment(2), output("cパd".as_bytes()));
    assert_eq!(held.front(), Some((Moment(1), 7)));
    assert!(held.pop().is_some());
    assert_eq!(held.start(), 7);
    assert!(held.is_past(7) && !held.is_past(8));
    assert!(held.cover(5, "abcパd"));
    assert_eq!(all(&mut held), "*＊*".as_bytes());
    assert_eq!(held.weight(), 0);
}

#[test]
fn broken_bytes_are_covered_as_they_show() {
    let mut held = Held::default();
    push(&mut held, Moment(1), output(b"a\xffb\xe3\x83c\xf0"));
    assert!(held.cover(0, "a\u{fffd}b\u{fffd}c\u{fffd}"));
    assert_eq!(all(&mut held), "***·**".as_bytes());
}

#[test]
fn a_row_of_a_code_loses_its_lengths_and_colours() {
    let mut held = Held::default();
    push(&mut held, Moment(1), output(b"go\r\n\x1b[40m  \x1b[4"));
    push(
        &mut held,
        Moment(2),
        output("7m█\x1b[3X\x1b[3C \x1b[0m\r\nend".as_bytes()),
    );
    // Two blanks, a block, three columns that were only erased, a blank.
    let cells = [(0, 9, 1), (1, 10, 1), (2, 16, 3), (6, 27, 1)];
    assert!(held.hide_row(&cells));
    assert!(!held.hide_row(&cells));
    let out = String::from_utf8(all(&mut held)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out, "go\r\n\x1b[40m▒▒▒▒▒▒▒\x1b[47m\x1b[0m\r\nend");
}

#[test]
fn words_of_facts_have_bytes_of_their_own() {
    let mut held = Held::default();
    let start = held.push_words(
        Moment(1),
        Event::Title("run abc".to_owned()),
        b"run abc\n".to_vec(),
    );
    push(&mut held, Moment(2), output(b"abc"));
    assert!(held.cover(start + 4, "abc"));
    assert_eq!(
        held.pop(),
        Some((Moment(1), Event::Title("run ***".to_owned())))
    );
    assert!(held.is_past(start + 8));
    assert_eq!(held.pop(), Some((Moment(2), output(b"abc"))));
}

#[test]
fn every_fact_finds_its_own_words() {
    let mut held = Held::default();
    let mut starts = Vec::new();
    for at in 0..9 {
        push(&mut held, Moment(at), output(b"x"));
        let words = format!("fact {at}\n");
        let event = Event::Title(format!("fact {at}"));
        starts.push(held.push_words(Moment(at), event, words.into_bytes()));
    }
    // Some are gone, and the rest still find theirs.
    for _ in 0..6 {
        assert!(held.pop().is_some());
    }
    assert!(!held.cover(starts[2] + 5, "2"));
    assert!(held.cover(starts[3] + 5, "3"));
    assert!(held.cover(starts[8], "fact 8"));
    let mut titles = Vec::new();
    while let Some((_, event)) = held.pop() {
        if let Event::Title(title) = event {
            titles.push(title);
        }
    }
    assert_eq!(titles[0], "fact *");
    assert_eq!(titles[1], "fact 4");
    assert_eq!(titles[5], "******");
}

#[test]
fn what_was_not_read_yet_stays_as_it_is() {
    let mut held = Held::default();
    held.push(Moment(1), output(b"abc"));
    held.push(Moment(2), output("\u{301}def".as_bytes()));
    assert_eq!((held.unread(), held.unread_bytes()), (Some(0), 8));
    held.read_next();
    // The mark sits on the last letter, but nobody has seen it.
    assert!(held.cover(0, "abcdef"));
    held.read_next();
    assert_eq!((held.unread(), held.unread_bytes()), (None, 0));
    assert_eq!(all(&mut held), "***\u{301}def".as_bytes());
}
