//! Editing one line in UTF-16 offsets.
use std::ops::Range;

use yebisu_input::{
    Document,
    document::{Step, utf16},
};

#[test]
fn marked_text_is_replaced_and_kept_apart() {
    let mut line = Document::with_text("ab");
    line.mark(None, "に", None);
    line.mark(None, "日本", Some(0..1));
    assert_eq!((line.text(), line.marked_text()), ("ab日本", "日本"));
    assert_eq!(line.selected(), 2..3);
    line.insert(None, "日本");
    assert_eq!((line.text(), line.marked()), ("ab日本", None));
}

#[test]
fn an_edit_inside_marked_text_keeps_the_rest_marked() {
    let mut line = Document::default();
    line.mark(None, "か😀変", None);
    assert!(line.edit_marked(&(1..3), ""));
    assert_eq!(line.marked_text(), "か変");
    assert!(!line.edit_marked(&(0..2), "x"), "the whole is not a part");
}

#[test]
fn offsets_never_split_a_character() {
    let mut line = Document::with_text("a😀b");
    line.select(2..2);
    assert_eq!(line.selected(), 1..1);
    line.step(false, Step::Char, false);
    assert_eq!(line.selected(), 3..3);
    assert!(line.delete(true, Step::Char));
    assert_eq!(line.text(), "ab");
}

#[test]
fn words_and_lines() {
    let mut line = Document::with_text("git push  origin");
    line.delete(true, Step::Word);
    assert_eq!(line.text(), "git push  ");
    line.delete(true, Step::Word);
    assert_eq!(line.text(), "git ");
    line.step(true, Step::Line, true);
    assert_eq!(line.selected_text(), Some("git "));
}

/// Each is one character as a person sees it.
const SEEN: [&str; 7] = [
    "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
    "\u{1f1ef}\u{1f1f5}",
    "\u{1f44d}\u{1f3fd}",
    "\u{304b}\u{3099}",
    "e\u{301}",
    "1\u{fe0f}\u{20e3}",
    "\u{d55c}",
];

#[test]
fn delete_takes_a_whole_character_as_it_is_seen() {
    for seen in SEEN {
        let mut line = Document::with_text(&format!("a{seen}"));
        assert!(line.delete(true, Step::Char));
        assert_eq!(line.text(), "a", "Delete behind {seen}");
        let mut line = Document::with_text(&format!("{seen}a"));
        line.select(0..0);
        assert!(line.delete(false, Step::Char));
        assert_eq!(line.text(), "a", "forward Delete before {seen}");
    }
}

#[test]
fn the_caret_and_a_selection_pass_a_whole_character() {
    for seen in SEEN {
        let len = utf16(seen);
        let mut line = Document::with_text(&format!("a{seen}"));
        line.step(true, Step::Char, false);
        assert_eq!(line.selected(), 1..1, "Left behind {seen}");
        line.insert(None, "x");
        assert_eq!(line.text(), format!("ax{seen}"));
        line.step(false, Step::Char, true);
        assert_eq!(line.selected_text(), Some(seen), "Shift-Right");
        assert_eq!(line.selected(), 2..2 + len);
    }
}

#[test]
fn a_range_with_a_part_of_a_character_selects_and_deletes_all_of_it() {
    for seen in SEEN.into_iter().filter(|seen| utf16(seen) > 1) {
        let end = 1 + utf16(seen);
        let text = format!("a{seen}b");
        let mut line = Document::with_text(&text);
        line.select(end - 1..end);
        assert_eq!(line.selected(), 1..end, "{seen}");
        line.select(end - 1..end - 1);
        assert_eq!(line.selected(), 1..1, "a caret goes in front of {seen}");
        line.insert(Some(end - 1..end), "");
        assert_eq!(line.text(), "ab", "{seen}");
    }
}

/// What an input source replaces is not made larger, but for half a pair.
#[test]
fn a_replacement_takes_the_range_it_names() {
    let mut line = Document::with_text("\u{304b}\u{3099}\u{1f600}");
    line.insert(Some(1..2), "x");
    assert_eq!(line.text(), "\u{304b}x\u{1f600}");
    assert_eq!(line.clamp(2..3), 2..4, "all of a pair");
    assert_eq!(line.clamp(3..3), 2..2, "a caret before it");
    line.insert(Some(3..4), "y");
    assert_eq!(line.text(), "\u{304b}xy");
}

#[test]
fn a_caret_does_not_stay_inside_a_character() {
    let mut line = Document::with_text("\u{301}x");
    line.select(0..0);
    line.insert(None, "e");
    assert_eq!(line.selected(), 2..2, "behind the accent it now has");
}

#[test]
fn offsets_can_be_anything() {
    let mut line = Document::with_text("abc");
    line.select(usize::MAX - 1..usize::MAX);
    assert_eq!(line.selected(), 3..3);
    line.select(Range { start: 3, end: 1 });
    assert_eq!((line.selected(), line.reversed()), (1..3, true));
    line.step(false, Step::Char, true);
    assert_eq!(line.selected(), 2..3, "the start is the end that moves");
    assert_eq!(line.clamp(Range { start: 9, end: 1 }), 1..3);
    line.mark(
        Some(9..12),
        "\u{306b}",
        Some(Range {
            start: usize::MAX,
            end: 0,
        }),
    );
    assert_eq!((line.marked(), line.selected()), (Some(3..4), 3..4));
    assert!(!line.edit_marked(&(4..9), "x"), "behind it");
}

/// The offsets of a pair's half, and what the text is then.
#[test]
fn an_edit_of_half_a_pair_inside_marked_text_keeps_the_mark_right() {
    let mut line = Document::with_text("a");
    line.mark(None, "\u{304b}\u{1f600}\u{5909}", None);
    assert!(line.edit_marked(&(3..4), "x"));
    assert_eq!(line.text(), "a\u{304b}x\u{5909}");
    assert_eq!(line.marked(), Some(1..4));
}

#[test]
fn a_word_ends_where_the_script_changes() {
    for (text, words) in [
        (
            "本番サーバーの監視",
            ["本番サーバーの", "本番サーバー", "本番"],
        ),
        ("らーめんを食べる", ["らーめんを食", "らーめんを", ""]),
        ("第3回Mac", ["第3回", "第3", "第"]),
        ("部署 監視、開始", ["部署 監視、", "部署 ", ""]),
        ("한국어 서버1 ok", ["한국어 서버1 ", "한국어 ", ""]),
        ("git push -f", ["git push -", "git ", ""]),
        ("deploy 🎉", ["deploy ", "", ""]),
        ("push 🎉🇯🇵 x", ["push 🎉🇯🇵 ", "push ", ""]),
        ("cafe\u{301} e\u{301}te\u{301}", ["cafe\u{301} ", "", ""]),
    ] {
        let mut line = Document::with_text(text);
        for left in words {
            line.delete(true, Step::Word);
            assert_eq!(line.text(), left, "Option-Delete in {text}");
        }
    }
}

#[test]
fn the_caret_stops_at_the_same_words_forward() {
    let mut line = Document::with_text("本番サーバーの deploy 🎉!");
    line.select(0..0);
    let mut stops = Vec::new();
    for _ in 0..6 {
        line.step(false, Step::Word, false);
        stops.push(line.selected().start);
    }
    assert_eq!(stops, [2, 6, 7, 14, 17, 18]);
}

#[test]
fn a_word_of_one_script_is_found_around_an_offset() {
    let line = Document::with_text("本番サーバーの deploy 🎉🎉");
    assert_eq!(line.word_at(1), 0..2);
    assert_eq!(line.word_at(2), 2..6, "between two words: the second");
    assert_eq!(line.word_at(4), 2..6);
    assert_eq!(line.word_at(7), 6..7, "the word before a blank");
    assert_eq!(line.word_at(16), 15..19, "in the middle of a pair");
    assert_eq!(line.word_at(99), 15..19);
}

#[test]
fn a_refused_composition_gives_back_what_it_replaced() {
    let mut line = Document::with_text("ab cd");
    line.select(Range { start: 5, end: 3 });
    let before = line.clone();
    line.mark(None, "\u{306b}", None);
    line.mark(None, "\u{306b}\u{307b}", None);
    assert_eq!(line.settled_text(), "ab cd");
    assert!(line.edit_marked(&(4..5), ""));
    line.give_back();
    assert_eq!(line, before, "selected as it was");

    line.mark(None, "\u{306b}", None);
    line.cancel();
    assert_eq!((line.text(), line.selected()), ("ab ", 3..3), "Escape");
    line.give_back();
    assert_eq!(line.text(), "ab ", "nothing is composed");
}
