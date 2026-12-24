//! The editor: UTF-16 offsets, marked text, dictated text and keys.
use yebisu_parity::{
    Error, Result,
    compose::{EditKey, Editor, MAX_TEXT_BYTES},
};

fn typed(text: &str) -> Result<Editor> {
    let mut editor = Editor::default();
    editor.replace(None, text)?;
    Ok(editor)
}

#[test]
fn japanese_composition_replaces_its_own_marked_text_only() -> Result<()> {
    let mut e = typed("abc")?;
    e.select(1..1, false);
    e.mark(None, "に", Some(1..1))?;
    e.mark(None, "にほんご", Some(4..4))?;
    assert_eq!(e.text(), "aにほんごbc");
    assert_eq!(e.marked(), Some(1..5));
    assert_eq!(e.selected(), 5..5);
    // The IME marks one clause of the conversion as selected.
    e.mark(None, "日本語", Some(0..2))?;
    assert_eq!(e.selected(), 1..3);
    e.replace(None, "日本語")?;
    assert_eq!(e.text(), "a日本語bc");
    assert_eq!(e.marked(), None);
    assert_eq!(e.selected(), 4..4);
    Ok(())
}

#[test]
fn a_cancelled_composition_leaves_the_text_as_it_was() -> Result<()> {
    let mut e = typed("abc")?;
    e.select(1..1, false);
    e.mark(None, "か", None)?;
    e.mark(None, "", None)?;
    assert_eq!(e.text(), "abc");
    assert_eq!((e.marked(), e.selected()), (None, 1..1));
    Ok(())
}

#[test]
fn unmark_keeps_the_composed_text() -> Result<()> {
    let mut e = Editor::default();
    e.mark(None, "かな", None)?;
    e.unmark();
    e.replace(None, "x")?;
    assert_eq!(e.text(), "かなx");
    Ok(())
}

#[test]
fn an_edit_inside_or_before_the_marked_text_keeps_the_composition() -> Result<()> {
    let mut e = typed("abc")?;
    e.mark(None, "かなた", None)?;
    e.replace(Some(4..5), "")?;
    assert_eq!((e.text(), e.marked()), ("abcかた", Some(3..5)));
    e.replace(Some(0..2), "")?;
    assert_eq!((e.text(), e.marked()), ("cかた", Some(1..3)));
    e.mark(None, "方", None)?;
    assert_eq!(e.text(), "c方");
    // An explicit range over all the marked text is the commit.
    e.replace(Some(1..2), "型")?;
    assert_eq!((e.text(), e.marked()), ("c型", None));
    Ok(())
}

#[test]
fn moving_the_caret_out_of_the_marked_text_commits_it() -> Result<()> {
    let mut e = typed("abc")?;
    e.mark(None, "かな", None)?;
    e.select(0..0, false);
    assert_eq!(e.marked(), None);
    e.replace(None, "X")?;
    assert_eq!(e.text(), "Xabcかな");
    Ok(())
}

#[test]
fn a_paste_never_replaces_text_that_is_still_composed() -> Result<()> {
    let mut e = Editor::default();
    e.mark(None, "今日は天気", Some(0..3))?;
    e.paste("X")?;
    assert_eq!((e.text(), e.marked()), ("今日は天気X", None));
    let mut e = typed("one two")?;
    e.select(4..7, false);
    e.paste("2")?;
    assert_eq!(e.text(), "one 2");
    Ok(())
}

#[test]
fn offsets_count_utf16_and_never_split_a_character() -> Result<()> {
    let mut e = typed("a😀b")?;
    assert_eq!(e.selected(), 4..4);
    assert_eq!(e.text_in(&(1..3)), (1..3, "😀"));
    assert_eq!(e.text_in(&(2..3)), (1..3, "😀"));
    e.replace(Some(2..2), "x")?;
    assert_eq!(e.text(), "a😀xb");
    e.replace(Some(1..2), "y")?;
    assert_eq!(e.text(), "ayxb");
    Ok(())
}

#[test]
fn wild_ranges_are_clamped() -> Result<()> {
    let mut e = typed("ab")?;
    e.replace(Some(usize::MAX..usize::MAX), "c")?;
    assert_eq!(e.text(), "abc");
    let backwards = std::ops::Range { start: 2, end: 1 };
    e.replace(Some(backwards.clone()), "-")?;
    assert_eq!(e.text(), "ab-c");
    e.select(usize::MAX - 1..usize::MAX, true);
    assert_eq!((e.selected(), e.reversed()), (4..4, false));
    e.mark(Some(0..usize::MAX), "か", Some(7..usize::MAX))?;
    assert_eq!((e.text(), e.selected()), ("か", 1..1));
    assert_eq!(e.text_in(&backwards).1, "");
    Ok(())
}

#[test]
fn backspace_removes_one_visible_character() -> Result<()> {
    for (text, left) in [
        ("a👨‍👩‍👧‍👦", "a"),
        ("a👍🏽", "a"),
        ("a🇯🇵🇫🇷", "a🇯🇵"),
        ("ae\u{301}", "a"),
        ("あか\u{3099}", "あ"),
        ("a❤\u{fe0f}", "a"),
        ("a\n", "a"),
        ("مرحبا", "مرحب"),
        ("", ""),
    ] {
        let mut e = typed(text)?;
        e.key(EditKey::Backspace, false);
        assert_eq!(e.text(), left, "{text:?}");
    }
    Ok(())
}

#[test]
fn delete_and_backspace_remove_a_selection_or_the_next_character() -> Result<()> {
    let mut e = typed("a👍🏽bcd")?;
    e.select(1..1, false);
    e.key(EditKey::Delete, false);
    assert_eq!((e.text(), e.selected()), ("abcd", 1..1));
    e.select(1..3, false);
    e.key(EditKey::Backspace, false);
    assert_eq!((e.text(), e.selected()), ("ad", 1..1));
    e.select(2..2, false);
    e.key(EditKey::Delete, false);
    assert_eq!(e.text(), "ad");
    Ok(())
}

#[test]
fn backspace_in_marked_text_shortens_the_composition() -> Result<()> {
    let mut e = typed("a")?;
    e.mark(None, "かな", None)?;
    e.key(EditKey::Backspace, false);
    assert_eq!((e.text(), e.marked()), ("aか", Some(1..2)));
    e.key(EditKey::Backspace, false);
    assert_eq!((e.text(), e.marked()), ("a", None));
    Ok(())
}

#[test]
fn arrows_move_by_visible_character_and_extend_from_the_anchor() -> Result<()> {
    let mut e = typed("a👨‍👩‍👧b")?;
    let end = e.len_utf16();
    assert_eq!(end, 10);
    e.key(EditKey::Left, false);
    e.key(EditKey::Left, false);
    assert_eq!(e.selected(), 1..1);
    e.key(EditKey::Right, true);
    assert_eq!((e.selected(), e.reversed()), (1..9, false));
    e.key(EditKey::Left, true);
    e.key(EditKey::Left, true);
    assert_eq!((e.selected(), e.reversed()), (0..1, true));
    assert_eq!(e.selected_text(), "a");
    e.key(EditKey::Right, false);
    assert_eq!((e.selected(), e.reversed()), (1..1, false));
    e.select_all();
    e.key(EditKey::Left, false);
    assert_eq!(e.selected(), 0..0);
    Ok(())
}

#[test]
fn home_and_end_stay_on_the_line() -> Result<()> {
    let mut e = typed("one\n二二\nthree")?;
    e.select(5..5, false);
    e.key(EditKey::Home, false);
    assert_eq!(e.selected(), 4..4);
    e.key(EditKey::End, true);
    assert_eq!(e.selected(), 4..6);
    e.key(EditKey::End, false);
    assert_eq!(e.selected(), 6..6);
    e.key(EditKey::Right, false);
    e.key(EditKey::End, false);
    assert_eq!(e.selected(), 12..12);
    Ok(())
}

#[test]
fn typed_text_is_cleaned_and_the_ime_caret_follows() -> Result<()> {
    let mut e = Editor::default();
    e.replace(None, "a\r\nb\u{1b}[201~c")?;
    assert_eq!(e.text(), "a\nb[201~c");
    let mut e = Editor::default();
    e.mark(None, "a\r\nb\u{1b}c", Some(4..5))?;
    assert_eq!((e.text(), e.selected()), ("a\nbc", 3..3));
    Ok(())
}

#[test]
fn text_over_the_limit_is_refused_and_nothing_changes() -> Result<()> {
    let too_large = Err(Error::TooLarge {
        what: "the text",
        limit: MAX_TEXT_BYTES,
    });
    let mut e = typed("ab")?;
    e.mark(None, "か", None)?;
    let before = e.clone();
    assert_eq!(e.replace(None, &"x".repeat(MAX_TEXT_BYTES)), too_large);
    assert_eq!(
        e.mark(None, &"x".repeat(MAX_TEXT_BYTES * 3), None),
        too_large
    );
    assert_eq!(e.paste(&"x".repeat(MAX_TEXT_BYTES)), too_large);
    assert_eq!(e, before);
    // CR LF text is measured after it is cleaned.
    let mut e = Editor::default();
    e.paste(&"\r\n".repeat(MAX_TEXT_BYTES))?;
    assert_eq!(e.text().len(), MAX_TEXT_BYTES);
    e.key(EditKey::Backspace, false);
    e.replace(None, "x")?;
    assert_eq!(e.replace(None, "x"), too_large);
    Ok(())
}

#[test]
fn dictated_words_are_replaced_by_each_result_until_they_settle() -> Result<()> {
    let mut e = typed("fix")?;
    e.set_provisional("the")?;
    assert_eq!((e.text(), e.provisional()), ("fix the", Some(3..7)));
    e.set_provisional("this bug")?;
    assert_eq!((e.text(), e.selected()), ("fix this bug", 12..12));
    e.set_provisional("")?;
    assert_eq!((e.text(), e.provisional()), ("fix", None));
    e.set_provisional("that bug")?;
    e.settle_provisional();
    assert_eq!((e.text(), e.provisional()), ("fix that bug", None));
    Ok(())
}

#[test]
fn dictation_never_overwrites_what_the_person_typed() -> Result<()> {
    // A selection is kept: the words go after it.
    let mut e = typed("keep me")?;
    e.select(0..4, false);
    e.set_provisional("please")?;
    assert_eq!(e.text(), "keep please me");
    // Text typed during dictation settles the words before it.
    e.replace(None, "!")?;
    assert_eq!((e.text(), e.provisional()), ("keep please! me", None));
    e.set_provisional("now")?;
    assert_eq!(e.text(), "keep please! now me");
    // A composition is kept, and the words go after all of it.
    let mut e = Editor::default();
    e.mark(None, "今日は天気", Some(0..3))?;
    e.set_provisional("です")?;
    assert_eq!((e.text(), e.marked()), ("今日は天気です", None));
    Ok(())
}

#[test]
fn a_caret_moved_during_dictation_stays_with_its_text() -> Result<()> {
    let mut e = typed("ab cd")?;
    e.set_provisional("one")?;
    e.select(1..1, false);
    e.set_provisional("one two")?;
    assert_eq!((e.text(), e.selected()), ("ab cd one two", 1..1));
    let mut e = typed("ab cd")?;
    e.select(2..2, false);
    e.set_provisional("x")?;
    assert_eq!(e.text(), "ab x cd");
    e.select(6..7, false);
    e.set_provisional("xyz")?;
    assert_eq!((e.text(), e.selected_text()), ("ab xyz cd", "d"));
    Ok(())
}

/// A small generator, so each run is the same.
struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap_or(0) % limit
    }
}

#[test]
fn offsets_stay_on_characters_after_any_sequence() -> Result<()> {
    let pieces = [
        "",
        "a",
        "か",
        "日本",
        "😀",
        "👨‍👩‍👧",
        "\r\n",
        "\u{1b}[201~",
        "\u{301}",
        "עב",
        "🇯",
    ];
    let keys = [
        EditKey::Backspace,
        EditKey::Delete,
        EditKey::Left,
        EditKey::Right,
        EditKey::Home,
        EditKey::End,
    ];
    let mut random = Random(7);
    let mut e = Editor::default();
    for round in 0..20_000 {
        let text = pieces[random.below(pieces.len())];
        let a = random.below(40);
        let b = random.below(40);
        let range = (random.below(3) == 0).then_some(a..b);
        match random.below(8) {
            0 | 1 => e.replace(range, text)?,
            2 | 3 => e.mark(range, text, Some(b..a))?,
            4 => e.set_provisional(text)?,
            5 => e.select(a..b, a.is_multiple_of(2)),
            6 => e.paste(text)?,
            _ => e.key(keys[a % keys.len()], b.is_multiple_of(2)),
        }
        let units = e.len_utf16();
        for span in [Some(e.selected()), e.marked(), e.provisional()]
            .into_iter()
            .flatten()
        {
            assert!(
                span.start <= span.end && span.end <= units,
                "{round} {span:?}"
            );
            assert_eq!(e.text_in(&span).0, span, "{round}");
        }
        assert!(e.marked().is_none() || e.provisional().is_none(), "{round}");
        if let Some(mark) = e.marked() {
            let caret = e.selected();
            assert!(!mark.is_empty(), "{round}");
            assert!(
                mark.start <= caret.start && caret.end <= mark.end,
                "{round}"
            );
        }
        assert!(!e.text().contains(['\u{1b}', '\r']), "{round}");
        if units > 60 {
            e = Editor::default();
        }
    }
    Ok(())
}

#[test]
fn text_put_beside_the_marked_text_is_not_part_of_it() -> Result<()> {
    for (at, before, after) in [
        (4, "ab日本x", "ab二本x"),
        (2, "abx日本", "abx二本"),
        (0, "xab日本", "xab二本"),
    ] {
        let mut e = typed("ab")?;
        e.mark(None, "日本", Some(1..1))?;
        e.replace(Some(at..at), "x")?;
        assert_eq!(e.text(), before);
        // The caret stays in the composition, where the next key goes.
        let mark = e.marked().ok_or(Error::Missing("the mark"))?;
        assert_eq!(e.text_in(&mark).1, "日本");
        assert!(mark.start <= e.selected().start && e.selected().end <= mark.end);
        e.mark(None, "二本", None)?;
        assert_eq!(e.text(), after);
    }
    Ok(())
}

#[test]
fn text_that_cleans_to_nothing_changes_nothing() -> Result<()> {
    let mut e = typed("keep me")?;
    e.select(0..4, true);
    let before = e.clone();
    e.mark(None, "\u{1b}", None)?;
    e.replace(None, "\u{7f}")?;
    e.paste("")?;
    // The recognizer heard no word yet.
    e.set_provisional("")?;
    assert_eq!(e, before);
    // A keyboard can give Return as CR.
    e.select(4..4, false);
    e.replace(None, "\r")?;
    e.paste("\r")?;
    assert_eq!(e.text(), "keep\n\n me");
    Ok(())
}

#[test]
fn shift_and_an_arrow_shorten_a_selection_by_one() -> Result<()> {
    let mut e = typed("abcd")?;
    e.select(1..4, false);
    e.key(EditKey::Left, true);
    assert_eq!((e.selected(), e.reversed()), (1..3, false));
    e.select(0..3, true);
    e.key(EditKey::Right, true);
    assert_eq!((e.selected(), e.reversed()), (1..3, true));
    Ok(())
}

#[test]
fn a_selection_in_dictated_words_that_go_away_is_a_plain_caret() -> Result<()> {
    let mut e = Editor::default();
    e.set_provisional("one two")?;
    e.select(4..7, true);
    e.set_provisional("one")?;
    assert_eq!((e.selected(), e.reversed()), (3..3, false));
    Ok(())
}
