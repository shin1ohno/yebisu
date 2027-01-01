use super::*;

fn lines(text: &str, columns: usize) -> Vec<String> {
    wrapped(text, columns).0
}

#[test]
fn no_line_is_wider_than_the_sheet() {
    assert_eq!(lines("0123456789ab", 8), ["01234567", "89ab"]);
    assert_eq!(lines("日本語です", 8), ["日本語で", "す"]);
    assert_eq!(lines("a\tb\r\n\nend\n", 8), ["a   b", "", "end"]);
    assert_eq!(lines("", 8), [""]);
    assert_eq!(lines("abc", 0), ["abc"]);
}

#[test]
fn nothing_hides_in_a_text() {
    assert_eq!(
        lines("if a\u{202e} {\u{1b}[0m", 20),
        ["if a\u{fffd} {\u{fffd}[0m"]
    );
}

/// The text system lays out a row on the UI thread, in the square of its length
/// for some scripts.
#[test]
fn no_row_has_many_letters_though_they_have_no_width() {
    for letter in ['\u{5b0}', '\u{301}', '\u{200b}', '\u{1160}'] {
        let text = format!("א{}", String::from(letter).repeat(1 << 17));
        let most = lines(&text, 100)
            .iter()
            .map(|row| row.chars().count())
            .max();
        assert!(most.is_some_and(|most| most <= 600), "{letter:?}: {most:?}");
    }
}

#[test]
fn a_text_of_breaks_ends() {
    let (lines, is_cut) = wrapped(&"\n".repeat(1 << 20), 80);
    assert_eq!((lines.len(), is_cut), (MAX_LINES, true));
    let (lines, is_cut) = wrapped(&"x".repeat(1 << 20), 8);
    assert_eq!((lines.len(), is_cut), ((1 << 20) / 8, false));
}
