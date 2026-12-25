use super::*;

#[test]
fn a_row_loses_its_frame_and_the_panel_beside_it() {
    assert_eq!(
        main_column("│ > write the docs        │"),
        "> write the docs"
    );
    assert_eq!(
        main_column("  Added 1 line            │ a.txt (untracked)"),
        "  Added 1 line"
    );
    // A table is one row, and so is a line of code with bars in it.
    assert_eq!(main_column("name │ size"), "name │ size");
    assert_eq!(main_column("   │"), "");
}

#[test]
fn gutters_are_told_from_text() {
    assert_eq!(bullet("● Done"), (Some(Bullet::Message), "Done"));
    assert_eq!(
        bullet("  ⎿  $ cargo test"),
        (Some(Bullet::Answer), "$ cargo test")
    );
    assert_eq!(bullet("❯ 1. Yes"), (Some(Bullet::Prompt), "1. Yes"));
    assert_eq!(bullet(">>> print(1)"), (None, ">>> print(1)"));
    assert_eq!(bullet(">= 3"), (None, ">= 3"));
    assert_eq!(bullet("   "), (None, ""));
}

#[test]
fn sentences_end_in_both_languages() {
    let all: Vec<&str> =
        sentences("Fixed in v1.2. All pass! 直しました。マージしてよいですか？").collect();
    assert_eq!(
        all,
        [
            "Fixed in v1.2.",
            "All pass!",
            "直しました。",
            "マージしてよいですか？"
        ]
    );
    assert!(is_question("Should I push?"));
    assert!(is_question("よいですか？"));
    assert!(!is_question("All pass!"));
}

#[test]
fn rows_join_with_blanks_only_where_words_need_them() {
    let mut text = String::new();
    join(&mut text, "All tests");
    join(&mut text, "  pass now.");
    assert_eq!(text, "All tests pass now.");
    let mut text = String::new();
    join(&mut text, "画面の文言を");
    join(&mut text, "日本語にした");
    assert_eq!(text, "画面の文言を日本語にした");
}

#[test]
fn cutting_respects_characters() {
    assert_eq!(clip("日本語", 2), "日本");
    assert_eq!(clip("ab", 2), "ab");
    assert_eq!(name(&"あ".repeat(80)).chars().count(), 61);
    assert_eq!(name("\n  Fix it \nmore"), "Fix it");
}

#[test]
fn counts_stand_before_their_word() {
    assert_eq!(
        count_before("1 failed, 12 passed, 13 total", "passed"),
        Some(12)
    );
    assert_eq!(
        count_before("ok. 5 passed; 0 failed; 1 ignored", "failed"),
        Some(0)
    );
    assert_eq!(count_before("passed", "passed"), None);
    assert_eq!(count_before("99999999999 passed", "passed"), None);
}

#[test]
fn evidence_is_compared_without_blanks_and_frames() {
    assert_eq!(squeeze("│ a  b │\t─"), "ab");
}

/// Words of a recording never act on the terminal that shows them.
#[test]
fn quotes_and_names_hold_only_what_can_be_read() {
    let evil = "a\u{1b}]52;c;eA==\u{7}b\tc\u{202e}d\u{200b}\u{2066}e\nf";
    assert_eq!(quote(evil), "a]52;c;eA==b cd\u{200b}e f");
    assert_eq!(name("\u{1b}[31mred\rover"), "[31mred");
    // Evidence is compared without them, so it is still found.
    assert_eq!(squeeze(evil), squeeze(&quote(evil)));
    // Joined families and Persian words keep what holds them together.
    assert_eq!(quote("👨\u{200d}👩"), "👨\u{200d}👩");
    assert_eq!(quote(&"\u{7}".repeat(500)), "");
    assert_eq!(quote(&"あ ".repeat(500)).chars().count(), QUOTE - 1);
}

#[test]
fn a_line_was_broken_where_the_next_word_had_no_room() {
    assert!(wrapped(
        "the lexer reads numbers with a",
        "sign and more",
        40
    ));
    assert!(!wrapped("Changes", "parser.rs keeps words", 40));
    // Japanese breaks anywhere, so only the room counts.
    assert!(wrapped(
        "読み込みは三倍の速さになり、古い記録も",
        "読めます。",
        44
    ));
    assert!(!wrapped("終わりました。", "次は索引です。", 44));
    // Nobody knows the width: rows of one paragraph belong together.
    assert!(wrapped("a", "b", 0));
    assert!(!wrapped("a", "", 0));
}
