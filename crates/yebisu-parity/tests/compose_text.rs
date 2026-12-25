//! What reaches the terminal: clean text, escaped paths and the template.
use yebisu_parity::{
    Error, Result,
    compose::{MAX_TEXT_BYTES, Template, clean, escape_path, trim_end_newlines},
};

#[test]
fn a_paste_cannot_end_its_own_brackets() {
    for (dirty, tidy) in [
        ("a\u{1b}[201~rm -rf /", "a[201~rm -rf /"),
        ("\u{1b}\u{1b}[201~", "[201~"),
        ("\u{9b}201~x", "201~x"),
        ("\u{1b}\u{9b}\u{1b}[2\u{0}01~", "[201~"),
        ("a\u{7f}\u{8}\u{7}\u{3}b", "ab"),
        ("a\u{85}\u{90}b", "ab"),
    ] {
        assert_eq!(clean(dirty), tidy, "{dirty:?}");
    }
    for code in 0..0x110000 {
        if let Some(c) = char::from_u32(code) {
            let text = clean(&c.to_string());
            assert!(
                text.chars()
                    .all(|c| !c.is_control() || c == '\n' || c == '\t'),
                "{code:x}"
            );
            assert_eq!(clean(&text), text, "{code:x}");
        }
    }
}

#[test]
fn line_ends_become_one_line_feed() {
    assert_eq!(clean("a\r\nb\rc\nd\r\r\ne"), "a\nb\nc\nd\n\ne");
    assert_eq!(clean("a\u{2028}b\u{2029}c"), "a\nb\nc");
}

#[test]
fn what_an_agent_reads_stays_byte_for_byte() {
    for text in [
        "/compact",
        "/model opus --effort \"high\"",
        "/review  two  spaces ",
        "Fix this:\n\n```rust\nfn main() {\n\tprintln!(\"{}\", 'a');\n}\n```\n\n- one\n  - two",
        "絵文字 👨‍👩‍👧‍👦 👍🏽 🇯🇵 と か\u{3099} e\u{301}",
        "שלום עולם \u{200f}abc\u{200e} مرحبا",
        "“quotes” — 'plain' $HOME `cmd` \\ ~",
        "　全角の空白",
    ] {
        assert_eq!(clean(text), text);
        assert_eq!(
            Template::new(text, 0).and_then(|t| t.render(&[])),
            Ok(text.into())
        );
    }
}

#[test]
fn return_is_never_a_trailing_newline() -> Result<()> {
    assert_eq!(trim_end_newlines("a\nb\n\r\n\n"), "a\nb");
    assert_eq!(trim_end_newlines("a \n"), "a ");
    assert_eq!(trim_end_newlines("\n"), "");
    assert_eq!(Template::new("ls\r\n\r\n", 0)?.render(&[])?, "ls");
    Ok(())
}

#[test]
fn paths_are_escaped_as_todays_image_paste_does() {
    for path in [
        "",
        "relative",
        "/line\nbreak",
        "/esc\u{1b}",
        "/del\u{7f}",
        "/c1\u{80}",
    ] {
        assert_eq!(
            escape_path(path),
            Err(Error::Invalid("the path from the host"))
        );
    }
    assert!(escape_path(&format!("/{}", "a".repeat(4096))).is_err());
    assert_eq!(
        escape_path(&format!("/{}", "a".repeat(4095))).map(|s| s.len()),
        Ok(4096)
    );
    for path in ["/日本語/paste-2.png", "/a_b-+,.:@%"] {
        assert_eq!(escape_path(path), Ok(path.into()));
    }
    assert_eq!(escape_path("/a b/'\"$"), Ok("/a\\ b/\\'\\\"\\$".to_owned()));
    assert_eq!(
        escape_path("/~;&|()<>*?`!#\\"),
        Ok("/\\~\\;\\&\\|\\(\\)\\<\\>\\*\\?\\`\\!\\#\\\\".to_owned())
    );
}

#[test]
fn only_plain_ascii_goes_to_the_shell_without_an_escape() {
    for c in ' '..='~' {
        let plain = c.is_ascii_alphanumeric() || "/._-+,:@%".contains(c);
        let escaped = if plain {
            format!("/{c}")
        } else {
            format!("/\\{c}")
        };
        assert_eq!(escape_path(&format!("/{c}")), Ok(escaped));
    }
}

#[test]
fn photos_follow_the_text_in_the_same_paste() -> Result<()> {
    let one = ["/tmp/a b.png".to_owned()];
    let two = ["/tmp/1.png".to_owned(), "/tmp/2.jpg".to_owned()];
    assert_eq!(
        Template::new("What is wrong here?", 1)?.render(&one)?,
        "What is wrong here? /tmp/a\\ b.png"
    );
    assert_eq!(
        Template::new("look ", 2)?.render(&two)?,
        "look /tmp/1.png /tmp/2.jpg"
    );
    assert_eq!(
        Template::new("first\nsecond\n", 2)?.render(&two)?,
        "first\nsecond\n/tmp/1.png /tmp/2.jpg"
    );
    assert_eq!(Template::new("", 2)?.render(&two)?, "/tmp/1.png /tmp/2.jpg");
    assert_eq!(
        Template::new("/review", 1)?.render(&one)?,
        "/review /tmp/a\\ b.png"
    );
    Ok(())
}

#[test]
fn a_template_needs_one_safe_path_for_each_photo() -> Result<()> {
    let template = Template::new("x", 2)?;
    let good = "/a.png".to_owned();
    assert_eq!(template.images(), 2);
    assert_eq!(
        template.render(std::slice::from_ref(&good)),
        Err(Error::Invalid("the number of photos"))
    );
    assert_eq!(
        template.render(&[good, "/b\u{1b}[201~.png".into()]),
        Err(Error::Invalid("the path from the host"))
    );
    Ok(())
}

#[test]
fn a_template_is_bounded_and_never_empty() {
    assert_eq!(Template::new("\n\n", 0), Err(Error::Missing("a message")));
    assert_eq!(Template::new(" 　\n", 0), Err(Error::Missing("a message")));
    assert!(matches!(
        Template::new(&"x".repeat(MAX_TEXT_BYTES + 1), 0),
        Err(Error::TooLarge { .. })
    ));
    assert!(matches!(
        Template::new("x", 9),
        Err(Error::TooLarge { limit: 8, .. })
    ));
}
