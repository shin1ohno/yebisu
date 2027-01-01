use super::{line, name};

#[test]
fn host_text_cannot_move_or_hide_what_is_drawn() {
    assert_eq!(
        line("a\u{202e}b\u{2066}c\u{1b}[31md\u{0}\u{feff}", 99),
        "abc[31md"
    );
    assert_eq!(line("\tx\ty", 99), "    x   y");
    assert_eq!(line("abcdef", 3), "abc…");
    assert_eq!(
        line("👩\u{200d}💻", 99),
        "👩\u{200d}💻",
        "a joined emoji stays"
    );
}

#[test]
fn two_names_that_differ_in_a_hidden_mark_look_different() {
    assert_ne!(name("a\u{200b}.md"), name("a.md"));
    assert_eq!(name("a\nb"), "a\u{fffd}b");
}

#[test]
fn a_blank_that_is_no_space_shows_in_a_name() {
    for ch in [
        '\u{3164}', '\u{115f}', '\u{1160}', '\u{ffa0}', '\u{2800}', '\u{34f}',
    ] {
        assert_eq!(name(&format!("a{ch}b")), "a\u{fffd}b", "{ch:?}");
        // In a file it is text, such as a picture of braille dots.
        assert_eq!(line(&format!("a{ch}b"), 9), format!("a{ch}b"));
    }
}
