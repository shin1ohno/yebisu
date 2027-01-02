//! `changes.py diff`'s answer as lines, and their code tokens.
use super::{
    super::{
        Error,
        diff::{CUT, Diff, Kind, MAX_LINES, parse},
        syntax::{Language, Token},
        text::MAX_COLUMNS,
    },
    diff_output,
};

fn read(kind: &str, cut: bool, data: &[u8], path: &str) -> Diff {
    parse(&diff_output(kind, cut, data), path.as_bytes()).unwrap_or_else(|error| panic!("{error}"))
}

fn shown(diff: &Diff) -> Vec<(Kind, Option<u32>, &str)> {
    diff.lines
        .iter()
        .map(|line| (line.kind, line.number, line.text.as_str()))
        .collect()
}

/// A removed `-- x` and an added `++ y` look like headers.
#[test]
fn hunk_lines_keep_their_marks_and_numbers() {
    let data = b"diff --git a/q.sql b/q.sql\nindex 1..2 100644\n--- a/q.sql\n+++ b/q.sql\n\
        @@ -3,3 +3,3 @@ fn x\n keep\n--- old\n+++ new\n\n\
        @@ -9 +12 @@\n-a\n\\ No newline at end of file\n+b\n\\ No newline at end of file\n";
    let diff = read("diff", false, data, "q.sql");
    const NO_BREAK: &str = "No line break at the end of the file";
    assert_eq!(
        shown(&diff),
        [
            (Kind::Hunk, None, "Line 3"),
            (Kind::Context, Some(3), "keep"),
            (Kind::Removed, Some(4), "-- old"),
            (Kind::Added, Some(4), "++ new"),
            (Kind::Context, Some(5), ""),
            (Kind::Hunk, None, "Line 12"),
            (Kind::Removed, Some(9), "a"),
            (Kind::Note, None, NO_BREAK),
            (Kind::Added, Some(12), "b"),
            (Kind::Note, None, NO_BREAK),
        ]
    );
    assert_eq!([Kind::Added.mark(), Kind::Removed.mark()], ["+", "-"]);
}

#[test]
fn files_without_lines_say_why() {
    let note = |kind: &str, data: &[u8]| {
        let diff = read(kind, false, data, "x");
        assert!(diff.lines.iter().all(|line| line.kind == Kind::Note));
        diff.lines[0].text.clone()
    };
    assert_eq!(note("diff", b""), "No difference from the last commit");
    let mode = b"diff --git a/x b/x\nold mode 100644\nnew mode 100755\n";
    assert_eq!(note("diff", mode), "The file mode changed");
    let binary = b"diff --git a/x b/x\nindex 1..2\nBinary files a/x and b/x differ\n";
    assert_eq!(note("diff", binary), "Binary file");
    assert_eq!(note("new", b"\x00\x01"), "Binary file");
    assert_eq!(note("new", b""), "Empty file");
    assert_eq!(
        parse(&diff_output("failed", false, b""), b"x"),
        Err(Error::Unreadable)
    );
    assert_eq!(parse(b"yebisu-changes\0diff\0", b"x"), Err(Error::Answer));
}

#[test]
fn a_cut_file_says_so_and_drops_its_half_line() {
    let diff = read("new", true, b"one\ntwo\nthr", "x");
    let texts: Vec<_> = diff.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts, ["one", "two", CUT]);
    let long = "x\n".repeat(MAX_LINES + 5);
    let diff = read("new", false, long.as_bytes(), "x");
    assert_eq!(diff.lines.len(), MAX_LINES + 1);
    assert_eq!(diff.lines[MAX_LINES].text, CUT);
}

#[test]
fn control_characters_are_never_drawn() {
    let data = "\tif\u{1b}[2J x\u{202e}\u{200b}y\0".replace('\0', "\u{7f}\r");
    let diff = read("new", false, data.as_bytes(), "x.c");
    assert_eq!(
        diff.lines[0].text,
        "    if\u{241b}[2J x\u{fffd}\u{fffd}y\u{2421}"
    );
    let long = format!("{}\n", "語".repeat(MAX_COLUMNS * 2));
    let diff = read("new", false, long.as_bytes(), "x");
    let text = &diff.lines[0].text;
    assert_eq!(text.chars().count(), MAX_COLUMNS + 1);
    assert!(text.ends_with('…'));
}

/// Characters nobody sees, but a compiler or an agent reads (Trojan Source,
/// blank names, hidden tags), are marked; emoji and joined scripts stay.
#[test]
fn invisible_characters_are_marked() {
    let hidden = [
        0xad, 0x34f, 0x61c, 0x115f, 0x1160, 0x180e, 0x200b, 0x200c, 0x200d, 0x200e, 0x202a, 0x2028,
        0x2060, 0x2066, 0x2069, 0x3164, 0xfe00, 0xfeff, 0xffa0, 0xfff9, 0xe0041, 0xe0100,
    ];
    for code in hidden {
        let c = char::from_u32(code).unwrap_or_else(|| panic!("{code:x}"));
        let diff = read("new", false, format!("a{c}b\n").as_bytes(), "x");
        assert_eq!(diff.lines[0].text, "a\u{fffd}b", "{code:x}");
    }
    for text in [
        "\u{1f469}\u{200d}\u{1f4bb}",
        "\u{2764}\u{fe0f}",
        "한글 क्\u{200d}ष",
    ] {
        let diff = read("new", false, text.as_bytes(), "x");
        assert_eq!(diff.lines[0].text, text);
    }
}

fn tokens<'a>(path: &str, line: &'a str) -> Vec<(&'a str, Token)> {
    Language::of(path.as_bytes())
        .tokens(line)
        .into_iter()
        .map(|(range, token)| (&line[range], token))
        .collect()
}

#[test]
fn code_is_coloured_by_the_file_name() {
    use Token::{Comment, Keyword, Number, String};
    assert_eq!(
        tokens("src/a.rs", "let a: &'a str = \"x\\\"y\"; // let 1"),
        [
            ("let", Keyword),
            ("\"x\\\"y\"", String),
            ("// let 1", Comment)
        ]
    );
    assert_eq!(
        tokens("a.rs", "for c in 0..=10u8 { '\\n' }"),
        [
            ("for", Keyword),
            ("in", Keyword),
            ("0", Number),
            ("10u8", Number),
            ("'\\n'", String)
        ]
    );
    assert_eq!(
        tokens("b.TSX", "const u = 'http://x' /* 1 */ + `a`"),
        [
            ("const", Keyword),
            ("'http://x'", String),
            ("/* 1 */", Comment),
            ("`a`", String)
        ]
    );
    assert_eq!(
        tokens("d/Makefile", "if x#y # z"),
        [("if", Keyword), ("# z", Comment)]
    );
    assert_eq!(
        tokens("q.sql", "SELECT 'é' -- x"),
        [("SELECT", Keyword), ("'é'", String), ("-- x", Comment)]
    );
    assert_eq!(tokens("a.rs", "   * let x"), [("   * let x", Comment)]);
    // A URL outside a string is no comment.
    assert_eq!(tokens("a.ts", "http://x let"), [("let", Keyword)]);
    assert_eq!(tokens("notes.txt", "let a = 1; // x"), []);
    assert_eq!(tokens("a.rs", "日本語 let"), [("let", Keyword)]);
}
