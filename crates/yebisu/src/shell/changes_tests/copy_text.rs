//! What Copy takes from the chosen lines of a difference (issue 62): the
//! model alone, without a window.
use super::{
    super::{
        diff::{Diff, Kind, parse},
        text::{MAX_COLUMNS, Source},
    },
    diff_output,
};

fn source(line: &[u8]) -> (String, Option<Source>) {
    let mut data = line.to_vec();
    data.push(b'\n');
    let diff: Diff = parse(&diff_output("new", false, &data), b"a.txt")
        .unwrap_or_else(|error| panic!("{error}"));
    let [line] = &diff.lines[..] else {
        panic!("{diff:?}");
    };
    assert_eq!(line.kind, Kind::Added);
    (line.text.clone(), line.source.clone())
}

/// The file's own characters are kept only where the drawn ones are others.
#[test]
fn issue_62_a_line_keeps_what_the_file_has_in_it() {
    for same in [
        "let x = 1;",
        "",
        "  日本語  ",
        "👩\u{200d}💻 ❤\u{fe0f}",
        "é",
    ] {
        assert_eq!(source(same.as_bytes()), (same.into(), None), "{same:?}");
    }
    let tabs = source(b"\tif a {\t \t");
    assert_eq!(tabs.0, "    if a {      ", "as it is drawn");
    let kept = tabs.1.unwrap_or_else(|| panic!("no source"));
    assert_eq!(kept.text, "\tif a {\t \t");
    assert!(!kept.hidden && !kept.cut, "{kept:?}");
}

/// The return of a Windows line end shows nowhere, so it is not copied; one
/// inside a line is drawn as a mark, and is.
#[test]
fn issue_62_a_windows_line_end_is_no_part_of_the_line() {
    assert_eq!(source(b"dir\r"), ("dir".into(), None));
    let (drawn, kept) = source(b"a\rb\r");
    assert_eq!(drawn, "a\u{240d}b");
    let kept = kept.unwrap_or_else(|| panic!("no source"));
    assert_eq!((kept.text.as_str(), kept.hidden), ("a\rb", true));
}

#[test]
fn issue_62_a_character_that_shows_nothing_is_told() {
    for (line, drawn) in [
        ("a\u{202e}b", "a\u{fffd}b"),
        ("a\u{200b}", "a\u{fffd}"),
        ("a\u{200d}b", "a\u{fffd}b"),
        ("\u{1b}[31m", "\u{241b}[31m"),
        ("\u{e0041}", "\u{fffd}"),
    ] {
        let (shown, kept) = source(line.as_bytes());
        assert_eq!(shown, drawn, "{line:?}");
        let kept = kept.unwrap_or_else(|| panic!("{line:?}: no source"));
        assert_eq!((kept.text.as_str(), kept.hidden), (line, true));
        assert!(!kept.cut);
    }
    // Bytes that are no text: the clipboard cannot hold them.
    assert_eq!(source(b"caf\xe9"), ("caf\u{fffd}".into(), None));
}

/// A long line is copied whole, and what hides past its cut end is told too.
#[test]
fn issue_62_a_cut_line_is_kept_whole() {
    let exact = "字".repeat(MAX_COLUMNS);
    assert_eq!(source(exact.as_bytes()), (exact.clone(), None));
    for (tail, hidden) in [("字", false), ("a\u{202e}b", true)] {
        let long = format!("{exact}{tail}");
        let (drawn, kept) = source(long.as_bytes());
        assert_eq!(drawn, format!("{exact}…"));
        let kept = kept.unwrap_or_else(|| panic!("no source"));
        assert_eq!(kept.text, long);
        assert_eq!((kept.cut, kept.hidden), (true, hidden));
    }
    // As long as a cut one, and ending as one does, but whole.
    let own = format!("{}…", "a".repeat(MAX_COLUMNS - 1));
    assert_eq!(source(own.as_bytes()), (own.clone(), None));
}
