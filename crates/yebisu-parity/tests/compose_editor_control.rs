//! Control-A E B F and Control-H D W U K in the message, with the rules of
//! yebisu's other fields (herdr-app #196).
use yebisu_parity::{
    Result,
    compose::{Composer, Desk, DraftKey, EditKey, Editor, Effect, Msg},
};

fn editor(text: &str, selected: std::ops::Range<usize>, reversed: bool) -> Result<Editor> {
    let mut editor = Editor::default();
    editor.replace(None, text)?;
    editor.select(selected, reversed);
    Ok(editor)
}

/// Presses Control with `key`; false when the editor has no such chord.
fn press(editor: &mut Editor, key: &str) -> bool {
    let chord = editor.control_key(key);
    if let Some(chord) = chord {
        editor.key(chord, false);
    }
    chord.is_some()
}

#[test]
fn issue_196_each_chord_edits_its_logical_line() -> Result<()> {
    // 日本 is two units, the crab two units of one character.
    let text = "ab 日本 🦀x\nsecond";
    for (at, key, left, caret) in [
        (6, "a", text, 0),
        (6, "e", text, 9),
        (12, "a", text, 10),
        (12, "e", text, 16),
        (8, "b", text, 6),
        (6, "f", text, 8),
        (10, "b", text, 9),
        (9, "f", text, 10),
        (0, "b", text, 0),
        (16, "f", text, 16),
        (8, "h", "ab 日本 x\nsecond", 6),
        (6, "d", "ab 日本 x\nsecond", 6),
        (10, "h", "ab 日本 🦀xsecond", 9),
        (9, "d", "ab 日本 🦀xsecond", 9),
        (0, "h", text, 0),
        (16, "d", text, 16),
        (5, "w", "ab  🦀x\nsecond", 3),
        (6, "w", "ab 🦀x\nsecond", 3),
        (10, "w", "ab 日本 second", 6),
        (0, "w", text, 0),
        (5, "u", " 🦀x\nsecond", 0),
        (12, "u", "ab 日本 🦀x\ncond", 10),
        // Command-Backspace joins the lines here; a shell's Control-U stops.
        (10, "u", text, 10),
        (0, "u", text, 0),
        (5, "k", "ab 日本\nsecond", 5),
        (9, "k", "ab 日本 🦀xsecond", 9),
        (12, "k", "ab 日本 🦀x\nse", 12),
        (16, "k", text, 16),
    ] {
        let mut editor = editor(text, at..at, false)?;
        assert!(press(&mut editor, key), "{key}");
        assert_eq!(
            (editor.text(), editor.selected()),
            (left, caret..caret),
            "Control-{key} at {at}"
        );
    }
    Ok(())
}

/// A shell's word ends at a blank; Option-Backspace stops at a dot too.
#[test]
fn issue_196_control_w_takes_a_path_whole() -> Result<()> {
    for (text, left) in [
        ("cat src/main.rs", "cat "),
        ("cat src/main.rs  ", "cat "),
        ("読んで\u{3000}日本語。", "読んで\u{3000}"),
        ("path", ""),
        ("  ", ""),
    ] {
        let end = text.encode_utf16().count();
        let mut editor = editor(text, end..end, false)?;
        assert!(press(&mut editor, "w"));
        assert_eq!(editor.text(), left, "{text:?}");
    }
    Ok(())
}

#[test]
fn issue_196_a_step_is_one_visible_character() -> Result<()> {
    // A family, a flag, a letter with a separate accent, a half-width kana
    // with its sound mark.
    for one in ["👩\u{200d}👩\u{200d}👧", "🇯🇵", "e\u{301}", "👍🏽"] {
        let text = format!("a{one}b");
        let (from, to) = (1, 1 + one.encode_utf16().count());
        for (at, key, left, caret) in [
            (to, "b", text.as_str(), from),
            (from, "f", text.as_str(), to),
            (to, "h", "ab", from),
            (from, "d", "ab", from),
        ] {
            let mut editor = editor(&text, at..at, false)?;
            press(&mut editor, key);
            assert_eq!(
                (editor.text(), editor.selected()),
                (left, caret..caret),
                "Control-{key} in {text:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn issue_196_a_selection_goes_whole_and_the_caret_leaves_it_on_its_side() -> Result<()> {
    let text = "one\ntwo\nthree";
    for reversed in [false, true] {
        for key in ["h", "d", "w", "u", "k"] {
            let mut editor = editor(text, 1..6, reversed)?;
            press(&mut editor, key);
            assert_eq!((editor.text(), editor.selected()), ("oo\nthree", 1..1));
        }
        for (key, caret) in [("b", 1), ("f", 6), ("a", 0), ("e", 7)] {
            let mut editor = editor(text, 1..6, reversed)?;
            press(&mut editor, key);
            assert_eq!(
                (editor.text(), editor.selected()),
                (text, caret..caret),
                "Control-{key}, reversed {reversed}"
            );
        }
    }
    Ok(())
}

#[test]
fn issue_196_the_input_method_keeps_the_chords_while_it_composes() -> Result<()> {
    let mut editor = editor("ab", 2..2, false)?;
    editor.mark(None, "へんかん", None)?;
    for key in ["a", "e", "b", "f", "h", "d", "w", "u", "k"] {
        assert_eq!(editor.control_key(key), None, "{key}");
    }
    editor.unmark();
    assert_eq!(editor.control_key("h"), Some(EditKey::Backspace));
    // Control-C, Control-Return and the rest are not the editor's.
    for key in [
        "c", "g", "j", "n", "p", "y", "z", "enter", "escape", "A", "",
    ] {
        assert_eq!(editor.control_key(key), None, "{key}");
    }
    Ok(())
}

fn sheet() -> Result<Composer> {
    let key = DraftKey {
        host: "h".into(),
        target: "pane:1".into(),
    };
    Desk::default().open(&key, true)
}

/// As for every key that removes text, later words must not bring it back.
#[test]
fn issue_196_a_chord_that_removes_text_ends_dictation() -> Result<()> {
    for (key, ends) in [
        (EditKey::LineStart, false),
        (EditKey::LineEnd, false),
        (EditKey::RemoveShellWord, true),
        (EditKey::RemoveToLineStart, true),
        (EditKey::RemoveToLineEnd, true),
    ] {
        let mut sheet = sheet()?;
        sheet.update(Msg::Paste("one two".into()));
        sheet.update(Msg::DictateToggle);
        let effects = sheet.update(Msg::Key { key, extend: false });
        let ended = matches!(effects.as_slice(), [Effect::CancelDictation(_)]);
        assert_eq!(ended, ends, "{key:?}: {effects:?}");
    }
    Ok(())
}

/// Each word or line that a chord removes comes back by itself; characters
/// that are removed one by one come back together.
#[test]
fn issue_196_undo_brings_back_what_each_chord_removed() -> Result<()> {
    let mut text = Editor::with_text("one two three\nfour")?;
    text.select(13..13, false);
    let mut seen = vec![text.text().to_owned()];
    for key in ["w", "w", "k", "u"] {
        assert!(press(&mut text, key));
        seen.push(text.text().to_owned());
    }
    assert_eq!(
        seen,
        [
            "one two three\nfour",
            "one two \nfour",
            "one \nfour",
            "one four",
            "four"
        ]
    );
    for before in seen.iter().rev().skip(1) {
        assert!(text.undo());
        assert_eq!(text.text(), before);
    }
    for after in &seen[1..] {
        assert!(text.redo());
        assert_eq!(text.text(), after);
    }

    let mut text = Editor::with_text("one two")?;
    text.select(7..7, false);
    for key in ["h", "h", "w", "h"] {
        assert!(press(&mut text, key));
    }
    assert_eq!(text.text(), "one");
    for before in ["one ", "one t", "one two"] {
        assert!(text.undo());
        assert_eq!(text.text(), before);
    }
    Ok(())
}
