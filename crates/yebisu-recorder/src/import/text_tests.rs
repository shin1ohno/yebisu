use super::*;

fn cut(prefix: &str, text: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    each_piece(prefix, Text::plain(text), |piece| {
        pieces.push(piece.to_owned())
    });
    pieces
}

#[test]
fn sequences_of_a_terminal_leave_only_text() {
    let cases = [
        ("\u{1b}[1;31mred\u{1b}[0m plain", "red plain"),
        ("gh\u{1b}[32mp_\u{1b}[Kx", "ghp_x"),
        (
            "\u{1b}]8;;https://e.example/x\u{1b}\\link\u{1b}]8;;\u{7}!",
            "link!",
        ),
        ("a\u{1b}]52;c;c2VjcmV0\u{7}b", "ab"),
        ("\u{1b}(Bx\u{1b}=y\u{1b}7z", "xyz"),
        ("\u{9b}31mx\u{85}y\u{0}z\u{7f}", "xyz"),
        // man pages strike a letter over itself.
        ("N\u{8}NA\u{8}AME", "NAME"),
        ("\u{8}\u{8}x", "x"),
        // Unfinished: the line after it is not swallowed.
        ("\u{1b}]0;title\nnext", "0;title\nnext"),
        ("\u{1b}[", ""),
        ("x\u{1b}", "x"),
        ("\u{1b}Pq#0\u{1b}[31mred", "red"),
        ("日本\u{1b}[7m語\u{1b}[m\tend\r\n", "日本語\tend\r\n"),
    ];
    for (raw, plain) in cases {
        assert_eq!(readable(raw), plain, "{raw:?}");
    }
    assert!(matches!(readable("nothing to do\n"), Cow::Borrowed(_)));
}

#[test]
fn pieces_end_with_lines_and_lose_nothing() {
    let text: String = (0..20_000).map(|n| format!("line {n} 日本語\n")).collect();
    let pieces = cut("name: ", &text);
    assert!(pieces.len() > 3);
    assert!(pieces.iter().all(|piece| piece.ends_with('\n')));
    // At most one unfinished line more, kept from the piece before.
    assert!(pieces.iter().all(|piece| piece.len() <= PIECE + 40));
    assert_eq!(pieces.concat(), format!("name: {text}"));
}

#[test]
fn a_long_line_is_cut_between_words() {
    let text = "word ".repeat(400_000);
    let pieces = cut("", &text);
    assert!(pieces.len() >= 2);
    assert!(pieces.iter().all(|piece| piece.ends_with(' ')));
    assert!(pieces.iter().all(|piece| piece.len() <= MAX_PIECE + 4));
    assert_eq!(pieces.concat(), text);
    // Without any place to cut, it still ends.
    let solid = "あ".repeat(700_000);
    assert_eq!(cut("", &solid).concat(), solid);
}

#[test]
fn a_key_block_is_never_cut() {
    let body = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+/\n".repeat(50);
    let key = format!("-----BEGIN RSA PRIVATE KEY-----\n{body}-----END RSA PRIVATE KEY-----\n");
    for before in (PIECE - key.len() - 200..PIECE + 200).step_by(97) {
        let filler = format!("{}\n", "x".repeat(99)).repeat(before / 100 + 1);
        let text = format!("{}\n{key}{filler}", &filler[..before]);
        let pieces = cut("", &text);
        assert_eq!(pieces.concat(), text);
        let whole = pieces.iter().filter(|piece| piece.contains(&key)).count();
        assert_eq!(whole, 1, "with {before} bytes before it");
    }
}

#[test]
fn a_key_block_that_never_ends_does_not_stop_the_text() {
    let text = format!(
        "-----BEGIN PRIVATE KEY-----\n{}",
        "row of a key\n".repeat(200_000)
    );
    let pieces = cut("", &text);
    assert_eq!(pieces.concat(), text);
    assert!(pieces.iter().all(|piece| piece.len() <= MAX_PIECE + 4));
}

fn rows(pieces: &[&str]) -> Vec<(String, bool)> {
    let mut rows = Rows::default();
    let mut lines = Vec::new();
    for piece in pieces {
        rows.each(piece, |line, goes_on| {
            lines.push((line.to_owned(), goes_on))
        });
    }
    lines
}

#[test]
fn a_line_knows_whether_it_stands_below_the_last() {
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, bool)]);
    let cases: [Case<'_>; 6] = [
        (&["a  \r\nb\n"], &[("a", true), ("b", true)]),
        (&["a\n", "b\n"], &[("a", true), ("b", true)]),
        (&["a\n\n", "b"], &[("a", true), ("b", false)]),
        (&["a\n   \nb\nc"], &[("a", true), ("b", false), ("c", true)]),
        // Drawn over, not below.
        (
            &["x\n10%\r 20%\r\nend"],
            &[("x", true), ("10%", true), (" 20%", false), ("end", true)],
        ),
        (&["\n\n", ""], &[]),
    ];
    for (pieces, expected) in cases {
        let got = rows(pieces);
        let got: Vec<_> = got.iter().map(|(line, on)| (line.as_str(), *on)).collect();
        assert_eq!(got, expected, "{pieces:?}");
    }
}

#[test]
fn a_long_line_goes_on_in_the_next() {
    let long = "日".repeat(MAX_LINE);
    let lines = rows(&[&format!("one\n\n{long}\nend")]);
    let (cut, goes_on): (Vec<_>, Vec<_>) = lines[1..lines.len() - 1].iter().cloned().unzip();
    assert_eq!(cut.concat(), long);
    assert!(cut.iter().all(|line| line.len() <= MAX_LINE));
    assert!(!goes_on[0] && goes_on[1..].iter().all(|on| *on));
}

#[test]
fn a_clip_is_one_line_of_whole_characters() {
    assert_eq!(clip("  a\n\tb  c ", 10), "a b c");
    assert_eq!(clip("日本語 です", 4), "日本語");
    assert_eq!(clip("日本語 です", 5), "日本語 で");
    assert_eq!(clip("abcdef", 3), "abc");
    assert_eq!(clip("", 3), "");
}
