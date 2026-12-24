//! The keys of a hardware keyboard that move and remove by word and line.
use yebisu_parity::{
    Result,
    compose::{EditKey, Editor},
};

fn editor(text: &str, caret: usize) -> Result<Editor> {
    let mut editor = Editor::default();
    editor.replace(None, text)?;
    editor.select(caret..caret, false);
    Ok(editor)
}

#[test]
fn words_and_the_whole_text_are_one_key_away() -> Result<()> {
    let text = "fix the bug, 日本 ok\nnext";
    for (from, key, to) in [
        (11, EditKey::WordLeft, 8),
        (12, EditKey::WordLeft, 8),
        (0, EditKey::WordLeft, 0),
        (3, EditKey::WordRight, 7),
        (0, EditKey::WordRight, 3),
        (23, EditKey::WordRight, 23),
        (9, EditKey::Top, 0),
        (9, EditKey::Bottom, 23),
    ] {
        let mut editor = editor(text, from)?;
        editor.key(key, false);
        assert_eq!(editor.selected(), to..to, "{key:?} from {from}");
        assert_eq!(editor.text(), text);
    }
    let mut editor = editor(text, 7)?;
    editor.key(EditKey::WordLeft, true);
    assert_eq!((editor.selected(), editor.reversed()), (4..7, true));
    Ok(())
}

#[test]
fn a_word_or_a_line_goes_at_once() -> Result<()> {
    for (text, caret, key, left) in [
        ("fix the bug", 11, EditKey::RemoveWord, "fix the "),
        ("fix the ", 8, EditKey::RemoveWord, "fix "),
        ("fix", 0, EditKey::RemoveWord, "fix"),
        ("one\ntwo three", 13, EditKey::RemoveLine, "one\n"),
        ("one\ntwo", 4, EditKey::RemoveLine, "onetwo"),
        ("one", 0, EditKey::RemoveLine, "one"),
    ] {
        let mut editor = editor(text, caret)?;
        editor.key(key, false);
        assert_eq!(editor.text(), left, "{key:?} in {text:?}");
    }
    let mut editor = editor("one two three", 0)?;
    editor.select(4..7, false);
    editor.key(EditKey::RemoveLine, false);
    assert_eq!(editor.text(), "one  three");
    Ok(())
}

#[test]
fn a_double_tap_selects_a_word() -> Result<()> {
    let editor = editor("fix  the\n\nbug", 0)?;
    for (at, word) in [
        (0, 0..3),
        (2, 0..3),
        (3, 3..5),
        (6, 5..8),
        (8, 8..8),
        (9, 9..9),
        (13, 13..13),
    ] {
        assert_eq!(editor.word_at(at), word, "at {at}");
    }
    Ok(())
}
