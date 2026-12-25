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
