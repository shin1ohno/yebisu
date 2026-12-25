//! The keys of both boxes, as the running programs took them.
use super::*;
use crate::wrap::{is_newline, tests::glyphs};

const CLAUDE: Manner = Manner {
    rule: Rule::Words,
    width: 36,
    old: false,
    single: false,
    packed: false,
};
const CODEX: Manner = Manner {
    rule: Rule::Breaks,
    width: 37,
    old: false,
    single: false,
    packed: false,
};

/// `|` marks the caret.
fn state(text: &str) -> State {
    let caret = text.chars().take_while(|&c| c != '|').count();
    let mut state = State::default();
    state.line.glyphs = glyphs(&text.replace('|', ""));
    state.line.caret = caret;
    state
}

fn shown(state: &State) -> String {
    let mut text = String::new();
    for (at, glyph) in state.line.glyphs.iter().enumerate() {
        if at == state.line.caret {
            text.push('|');
        }
        text.push_str(glyph.sym.as_str());
    }
    if state.line.at_end() {
        text.push('|');
    }
    text
}

fn key(name: &str) -> Key {
    let (ctrl, alt) = (name.starts_with("c-"), name.starts_with("a-"));
    let mods = Mods {
        ctrl,
        alt,
        ..Mods::NONE
    };
    let named = match name {
        "home" => Named::Home,
        "end" => Named::End,
        "up" => Named::Up,
        "down" => Named::Down,
        _ => return Key::Chord(name.chars().last().unwrap_or(' '), mods),
    };
    Key::Named(named, mods)
}

/// The text after `keys`, and the kind of the last edit.
fn after(manner: Manner, text: &str, keys: &str) -> (String, Option<Edit>) {
    let mut now = state(text);
    let mut kind = None;
    for name in keys.split(' ') {
        let (edit, next) = press(&now, &key(name), manner, Style::default());
        let Some(next) = next else {
            return ("silent".to_owned(), edit);
        };
        (now, kind) = (next, edit);
    }
    (shown(&now), kind)
}

fn text(manner: Manner, text: &str, keys: &str) -> String {
    after(manner, text, keys).0
}

#[test]
fn word_keys_differ_between_the_programs() {
    let line = "foo-bar (a b)|";
    assert_eq!(text(CLAUDE, line, "a-b"), "foo-bar (a |b)");
    assert_eq!(text(CODEX, line, "a-b"), "foo-bar (a b|)");
    // Ctrl+W: back to a blank, or one piece.
    assert_eq!(text(CLAUDE, line, "c-w"), "foo-bar (a |");
    assert_eq!(text(CODEX, line, "c-w"), "foo-bar (a b|");
    assert_eq!(text(CLAUDE, "|foo-bar baz", "a-f"), "foo|-bar baz");
    assert_eq!(text(CODEX, "foo|-bar baz", "a-f"), "foo-|bar baz");
    assert_eq!(text(CODEX, "|foo-bar baz", "a-d"), "|-bar baz");
}

/// Claude Code cuts Japanese with a dictionary; Codex takes one letter.
#[test]
fn japanese_words() {
    assert_eq!(text(CLAUDE, "今日は天気|", "a-b"), "silent");
    assert_eq!(text(CLAUDE, "今日 は天気|", "c-w"), "今日 |");
    assert_eq!(text(CODEX, "今日は天気|", "a-b"), "今日は天|気");
    assert_eq!(text(CODEX, "の カタカナ|", "c-w"), "の |");
}

/// Versions that look alike disagree here, so it is a kind of its own.
#[test]
fn word_keys_that_changed_need_a_proof() {
    assert_eq!(after(CLAUDE, "|one two", "a-f").1, Some(Edit::NewWords));
    assert_eq!(after(CLAUDE, "x (a|", "c-w").1, Some(Edit::NewWords));
    assert_eq!(after(CLAUDE, "one two|", "c-w").1, Some(Edit::KillWord));
    assert_eq!(after(CLAUDE, "say it's|", "a-b").1, Some(Edit::NewWords));
    assert_eq!(after(CLAUDE, "say its|", "a-b").1, Some(Edit::WordLeft));
    assert_eq!(after(CODEX, "say it's|", "a-b").1, Some(Edit::WordLeft));
}

const ROWS: &str =
    "the quick brown fox jumps over the lazy dog and the cat sat down again on the mat";

#[test]
fn claude_moves_by_rows_and_a_second_press_goes_on() {
    let line = format!("{ROWS}|");
    let at = |keys: &str| text(CLAUDE, &line, keys);
    assert_eq!(at("home"), ROWS.replace("on the mat", "|on the mat"));
    assert_eq!(at("home home"), ROWS.replace("lazy", "|lazy"));
    assert_eq!(at("home home end"), ROWS.replace("again ", "again| "));
    assert_eq!(at("home home end end"), line);
    assert_eq!(at("home home end home c-e"), line);
    assert_eq!(at("c-a"), format!("|{ROWS}"));
}

/// The second End does not go on when an up key had stopped short.
#[test]
fn end_after_a_short_up_stays_on_the_row() {
    let line = "short line\na much longer line|";
    assert_eq!(
        text(CLAUDE, line, "up end"),
        "short line|\na much longer line"
    );
    assert_eq!(
        text(CLAUDE, line, "up end end"),
        "short line\na much longer line|"
    );
}

#[test]
fn claude_kills_visual_rows() {
    let line = format!("{ROWS}|");
    let kept = "the quick brown fox jumps over the lazy dog and the cat sat down again |";
    assert_eq!(text(CLAUDE, &line, "c-u"), kept);
    // At the start of a continued row the whole row before it goes.
    let kept = "the quick brown fox jumps over the |on the mat";
    assert_eq!(text(CLAUDE, &line, "home c-u"), kept);
    let kept = "the quick brown fox jumps over the lazy dog and the cat sat down again|on the mat";
    assert_eq!(text(CLAUDE, &line, "home home end c-k"), kept);
}

#[test]
fn codex_kills_and_moves_by_lines() {
    let line = "one two\nthree|";
    assert_eq!(text(CODEX, line, "c-u"), "one two\n|");
    assert_eq!(text(CODEX, line, "c-u c-u"), "one two|");
    assert_eq!(text(CODEX, line, "c-a c-a"), "|one two\nthree");
    assert_eq!(text(CODEX, line, "c-a c-a c-e c-e"), "one two\nthree|");
    assert_eq!(text(CODEX, line, "home home"), "one two\n|three");
}

#[test]
fn up_and_down_keep_their_column() {
    let line = "one two three\nfour\nfive six sev|en";
    for manner in [CLAUDE, CODEX] {
        let moved = "one two thre|e\nfour\nfive six seven";
        assert_eq!(text(manner, line, "up up"), moved);
    }
}

/// Beyond the text's edges lies the history, for each program in its way.
#[test]
fn up_and_down_at_the_edges() {
    assert_eq!(text(CLAUDE, "ab|c", "up"), "silent");
    assert_eq!(text(CLAUDE, "ab|c", "down"), "ab|c");
    assert_eq!(text(CODEX, "ab|c", "up"), "|abc");
    assert_eq!(text(CODEX, "ab|c", "down down"), "abc|");
    assert_eq!(text(CODEX, "|", "up"), "silent");
    // A message found on the screen may come from the history.
    let mut recalled = state("abc|");
    recalled.line.foreign = true;
    let press = |manner, name| press(&recalled, &key(name), manner, Style::default()).1;
    assert!(press(CODEX, "up").is_none() && press(CLAUDE, "down").is_none());
}

#[test]
fn pasted_lines_show_until_claude_folds_them() {
    let paste = |manner, text: &str| {
        press(
            &state("|"),
            &Key::Paste(text.to_owned()),
            manner,
            Style::default(),
        )
        .1
        .map(|state| shown(&state))
    };
    assert_eq!(paste(CLAUDE, "a\nb\nc").as_deref(), Some("a\nb\nc|"));
    assert_eq!(paste(CLAUDE, "a\nb\nc\nd"), None);
    assert_eq!(paste(CODEX, "a\nb\nc\nd").as_deref(), Some("a\nb\nc\nd|"));
    assert_eq!(paste(CODEX, "!ls"), None);
}

#[test]
fn mode_characters_and_unknown_widths_are_silent() {
    let typed = |text: &str, c: &str| {
        press(
            &state(text),
            &Key::Text(c.to_owned()),
            CLAUDE,
            Style::default(),
        )
        .1
        .is_some()
    };
    assert!(typed("|", "!") && !typed("|ab", "!") && !typed("|", "?"));
    assert!(typed("a|", "!") && typed("a|", "?") && typed("|", "/"));
    assert!(!typed("a|", "😀") && !typed("a|", "\u{fe0f}"));
}

/// Keys with nothing to act on are known to change nothing, except where
/// they open something in an empty box.
#[test]
fn keys_at_the_ends_of_a_text() {
    for manner in [CLAUDE, CODEX] {
        assert_eq!(text(manner, "|ab", "c-b c-h"), "|ab");
        assert_eq!(text(manner, "ab|", "c-f c-k"), "ab|");
        assert_eq!(text(manner, "|", "c-b"), "silent");
    }
    let line = |text: &str| state(text).line;
    assert!(deletes(&key("c-d"), &line("ab|")).is_some());
    assert!(deletes(&key("c-d"), &line("|")).is_none());
}

#[test]
fn newline_keys_by_version() {
    let old = Manner {
        old: true,
        ..CLAUDE
    };
    let shift = Key::Named(
        Named::Enter,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    let types = |key: &Key, manner| newline(key, manner).is_some();
    assert!(types(&shift, CLAUDE) && types(&shift, old) && types(&shift, CODEX));
    assert!(types(&key("c-j"), CLAUDE) && !types(&key("c-j"), old));
    assert!(!types(&Key::Named(Named::Enter, Mods::NONE), CLAUDE));
    let mut line = state("ab|");
    line = press(&line, &Key::Text(NEWLINE.into()), CLAUDE, Style::default())
        .1
        .unwrap_or_default();
    assert!(line.line.glyphs.last().is_some_and(is_newline));
}

/// A folded paste is one letter for arrows and Backspace.
#[test]
fn a_chip_is_one_letter() {
    let line = "see [Pasted text #1 +11 lines]| ok";
    for manner in [CLAUDE, CODEX] {
        assert_eq!(
            text(manner, line, "c-b"),
            "see |[Pasted text #1 +11 lines] ok"
        );
        assert_eq!(text(manner, line, "c-b c-f"), line);
        assert_eq!(text(manner, line, "c-h"), "see | ok");
        assert_eq!(
            text(manner, line, "c-b c-h"),
            "see|[Pasted text #1 +11 lines] ok"
        );
    }
}

/// Up to about 2.1.55 Ctrl+A and Ctrl+E go by rows, and End steps over the
/// blank a row was broken at.
#[test]
fn old_versions_take_line_keys_for_row_keys() {
    let old = Manner {
        old: true,
        ..CLAUDE
    };
    let line = format!("{ROWS}|");
    assert_eq!(
        text(old, &line, "c-a"),
        ROWS.replace("on the mat", "|on the mat")
    );
    assert_eq!(text(old, &line, "c-a c-a"), ROWS.replace("lazy", "|lazy"));
    assert_eq!(
        text(old, &line, "home home home c-e"),
        ROWS.replace("lazy", "|lazy")
    );
    assert_eq!(text(CLAUDE, &line, "c-a"), format!("|{ROWS}"));
}

/// End needs a proof only where a row was broken at a blank, not at the end
/// of a line.
#[test]
fn end_is_doubted_only_on_a_broken_row() {
    assert_eq!(
        after(CLAUDE, "one t|wo\nthree", "end").1,
        Some(Edit::RowEnd)
    );
    let line = format!("|{ROWS}");
    assert_eq!(after(CLAUDE, &line, "end").1, Some(Edit::RowBreak));
}
