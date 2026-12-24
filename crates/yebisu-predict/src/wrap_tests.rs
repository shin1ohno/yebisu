use super::*;
use crate::Style;
use unicode_width::UnicodeWidthChar;

/// Glyphs of `text`, a newline as its own glyph of no width.
pub(crate) fn glyphs(text: &str) -> Vec<Glyph> {
    text.chars()
        .map(|c| {
            let mut glyph = Glyph::new(&c.to_string(), Style::default(), false);
            glyph.width = u8::try_from(c.width().unwrap_or(0)).unwrap_or(0);
            glyph
        })
        .collect()
}

/// `width TAB text TAB row starts TAB caret places`, as another
/// implementation of the same rule wrote them.
#[test]
#[ignore = "needs a file of expected places"]
fn breaks_like_the_reference() {
    let path = std::env::var("BREAKS_TSV").unwrap_or_default();
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let (mut seen, mut wrong, mut silent) = (0, 0, 0);
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        let [width, text, starts, places] = parts[..] else {
            continue;
        };
        let text = text.replace("\\n", "\n").replace("\\\\", "\\");
        let expected: Vec<(u16, u16)> = places
            .split_whitespace()
            .filter_map(|place| place.split_once(','))
            .filter_map(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
            .collect();
        seen += 1;
        let got = rows(&glyphs(&text), Rule::Breaks, width.parse().unwrap_or(0));
        let Some(got) = got else {
            silent += 1;
            continue;
        };
        if got.carets != expected {
            wrong += 1;
            if wrong < 12 {
                let at = got.carets.iter().zip(&expected).position(|(a, b)| a != b);
                println!(
                    "{width} {text:?} rows at bytes {starts}\n  differs at {at:?}: {:?} for {:?}",
                    at.and_then(|at| got.carets.get(at)),
                    at.and_then(|at| expected.get(at))
                );
            }
        }
    }
    println!("{seen} texts, {silent} silent, {wrong} differ");
    assert!(seen > 0 && wrong == 0);
}

/// The rows as text, swallowed blanks left out, and the caret at the end.
fn laid(text: &str, rule: Rule, width: u16) -> (Vec<String>, (u16, u16)) {
    let glyphs = glyphs(text);
    let Some(rows) = rows(&glyphs, rule, width) else {
        return (Vec::new(), (0, 0));
    };
    let mut lines = vec![String::new(); usize::from(rows.count)];
    for (glyph, place) in glyphs.iter().zip(&rows.glyphs) {
        if let Some(line) = place.and_then(|place| lines.get_mut(usize::from(place.1))) {
            line.push_str(glyph.sym.as_str());
        }
    }
    (lines, rows.carets.last().copied().unwrap_or_default())
}

fn lines(text: &str, rule: Rule, width: u16) -> Vec<String> {
    laid(text, rule, width).0
}

const FULL: &str = "aaaaaaaaaa bbbbbbbbbb cccccccccc ddd";

// Claude Code at 40 columns: 36 columns of text.

#[test]
fn claude_keeps_the_caret_behind_a_full_row() {
    assert_eq!(
        laid(FULL, Rule::Words, 36),
        (vec![FULL.to_owned()], (36, 0))
    );
}

#[test]
fn claude_swallows_blanks_that_start_a_continued_row() {
    let text = format!("{FULL}      ");
    assert_eq!(laid(&text, Rule::Words, 36).1, (0, 1));
    let text = format!("{FULL}      eee");
    assert_eq!(
        laid(&text, Rule::Words, 36),
        (vec![FULL.into(), "eee".into()], (3, 1))
    );
}

#[test]
fn claude_moves_a_word_whole_and_cuts_one_longer_than_a_row() {
    let word = "cdefghijklmnopqrstuvwxyz0123456789";
    // 34 letters fit on a row of their own.
    assert_eq!(lines(&format!("ab {word}"), Rule::Words, 36), ["ab ", word]);
    // 37 do not: the word is cut where it stands.
    let rows = lines(&format!("ab {word}ABC"), Rule::Words, 36);
    assert_eq!(rows, ["ab cdefghijklmnopqrstuvwxyz012345678", "9ABC"]);
}

#[test]
fn claude_parts_wide_letters_anywhere_and_never_splits_one() {
    let text = "あいうえおかきくけこ";
    assert_eq!(
        lines(text, Rule::Words, 9),
        ["あいうえ", "おかきく", "けこ"]
    );
}

// Codex at 40 columns: 37 columns of text.

#[test]
fn codex_opens_an_empty_row_behind_a_full_one() {
    let text = format!("{FULL}d");
    assert_eq!(
        laid(&text, Rule::Breaks, 37),
        (vec![text.clone(), String::new()], (0, 1))
    );
}

#[test]
fn codex_breaks_after_a_slash_and_a_hyphen_between_letters() {
    assert_eq!(lines("see src/main", Rule::Breaks, 9), ["see src/", "main"]);
    assert_eq!(lines("a well-known", Rule::Breaks, 9), ["a well-", "known"]);
    assert_eq!(lines("use --verify", Rule::Breaks, 9), ["use ", "--verify"]);
}

#[test]
fn codex_keeps_japanese_marks_with_the_letter_before() {
    assert_eq!(lines("あいうえ。お", Rule::Breaks, 8), ["あいう", "え。お"]);
}

#[test]
fn newlines_start_rows_in_both() {
    for rule in [Rule::Words, Rule::Breaks] {
        assert_eq!(
            laid("ab\n\ncd", rule, 20),
            (vec!["ab".into(), String::new(), "cd".into()], (2, 2))
        );
    }
}

/// A row end read off the screen may hide a blank or a newline: typing on
/// the last row is known all the same, a change of the first one is not.
#[test]
fn a_doubtful_row_end_silences_only_what_depends_on_it() {
    let mut text = glyphs(FULL);
    text.push(doubt([false, true, true]));
    text.extend(glyphs("eee"));
    assert!(rows(&text, Rule::Words, 36).is_some());
    text.drain(..4);
    assert_eq!(rows(&text, Rule::Words, 36), None);
}
