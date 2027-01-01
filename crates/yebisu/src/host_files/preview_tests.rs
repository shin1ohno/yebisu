use super::{MAX_TEXT, Preview, Source, is_markdown};
use crate::host_files::{lexer::Colour, markdown::Kind};
use image::{ExtendedColorType, ImageEncoder as _, codecs::png::PngEncoder};

fn text(name: &str, bytes: &[u8]) -> Source {
    match Preview::build(name, bytes) {
        Preview::Markdown { source, .. } | Preview::Text(source) => (*source).clone(),
        other => panic!("{name}: {other:?}"),
    }
}

/// Bytes no file format starts with, the same on every run.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    })
    .take(length)
    .collect()
}

#[test]
fn issue_91_a_markdown_file_is_formatted_and_keeps_its_source() {
    let Preview::Markdown { document, source } =
        Preview::build("README.md", b"# Title\n\n- a\n- b\n")
    else {
        panic!("not Markdown")
    };
    assert!(matches!(&document.blocks[0].kind, Kind::Heading { text, .. } if text.text == "Title"));
    assert!(matches!(&document.blocks[1].kind, Kind::Item { text, .. } if text.text == "a"));
    assert_eq!(source.lines, ["# Title", "", "- a", "- b"]);
}

#[test]
fn issue_91_bytes_that_are_no_text_give_no_preview() {
    for bytes in [noise(4096), b"abc\0def".to_vec(), vec![0xff; 64]] {
        assert!(
            matches!(Preview::build("notes.md", &bytes), Preview::Binary(size) if size == bytes.len())
        );
    }
}

#[test]
fn text_in_other_encodings_and_without_any_is_read() {
    assert_eq!(text("a.txt", b"\xff\xfeh\0i\0").lines, ["hi"]);
    assert_eq!(
        text("a.txt", b"caf\xe9 au lait, and a little more text").lines,
        ["caf\u{fffd} au lait, and a little more text"]
    );
    assert_eq!(text("empty", b"").lines, Vec::<String>::new());
}

#[test]
fn a_long_text_is_cut_and_says_so() {
    let long = text("log", "é\n".repeat(MAX_TEXT).as_bytes());
    assert!(long.cut && long.lines.len() == 50_000);
    let line = text("one", "x".repeat(MAX_TEXT).as_bytes());
    assert!(!line.cut && line.lines[0].chars().count() == 2001);
}

#[test]
fn a_markdown_name_is_told_by_its_ending() {
    for name in ["a.md", "README.MD", "x.y.markdown"] {
        assert!(is_markdown(name), "{name}");
    }
    for name in ["md", ".md", "docs/.md", "a.mdx", "a.md.txt"] {
        assert!(!is_markdown(name), "{name}");
    }
}

#[test]
fn issue_91_the_bytes_tell_what_a_file_is_whatever_its_name() {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&[0; 4 * 200 * 100], 200, 100, ExtendedColorType::Rgba8)
        .unwrap_or_else(|e| panic!("{e}"));
    for name in ["shot.png", "README.md", "a.pdf"] {
        assert!(
            matches!(Preview::build(name, &png), Preview::Picture(shown) if shown.width == 200),
            "{name}"
        );
    }
    assert!(matches!(
        Preview::build("a.txt", b"%PDF-1.7\n%\xe2\xe3\n"),
        Preview::Pdf(13)
    ));
    // A text that only speaks of PDF is text.
    let words = text("notes.txt", b"starts with %PDF-1.7\n");
    assert_eq!(words.lines, ["starts with %PDF-1.7"]);
}

#[test]
fn issue_1049_the_source_view_has_colours_by_file_name() {
    let source = text("go.mod", b"module a.test\n// c\n");
    assert_eq!(source.colours[0], [(0..6, Colour::Keyword)]);
    assert_eq!(source.colours[1], [(0..4, Colour::Comment)]);
    assert_eq!(text("go.txt", b"module a.test\n").colours, [vec![]]);
}

/// One endless line is cut by its bytes, and both views say so.
#[test]
fn a_long_line_is_cut_and_both_views_say_so() {
    let long = vec![b'x'; MAX_TEXT + 1];
    let whole = &long[..MAX_TEXT];
    for (bytes, cut) in [(&long[..], true), (whole, false)] {
        assert_eq!(text("a.txt", bytes).cut, cut);
        match Preview::build("a.md", bytes) {
            Preview::Markdown { document, source } => {
                assert_eq!((document.cut, source.cut), (cut, cut));
            }
            other => panic!("{other:?}"),
        }
    }
}
