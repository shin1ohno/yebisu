//! Issue 61: a changed row is seen, and its text reads, in every theme.
use super::{
    super::{
        colors::Colors,
        diff::{Kind, parse},
        syntax::Token,
    },
    diff_output,
};
use crate::{
    theme::Theme,
    theme_picker::{
        Palette, SUPPORTED,
        custom::{CustomTheme, Roles},
    },
};
use std::collections::BTreeMap;

/// WCAG contrast, written out here so the code under test does not judge
/// itself.
fn contrast(a: u32, b: u32) -> f64 {
    let luminance = |color: u32| {
        let channel = |shift: u32| {
            let value = f64::from((color >> shift) & 0xff) / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn themes() -> Vec<(String, Theme)> {
    let mut themes: Vec<_> = SUPPORTED
        .iter()
        .map(|palette| (palette.key().to_owned(), Theme::from_palette(*palette)))
        .collect();
    // An imported theme can have any ground; a light one is common.
    for (background, foreground) in [
        (0xffffff, 0x1f2328),
        (0xfdf6e3, 0x657b83),
        (0x808080, 0x808080),
        (0x777777, 0x000000),
        (0x000000, 0x111111),
        (0xbf616a, 0xffffff),
        (0xa3be8c, 0x000000),
    ] {
        let custom = CustomTheme {
            name: String::new(),
            roles: Roles {
                background: Some(background),
                foreground: Some(foreground),
                ..Roles::default()
            },
            palette: BTreeMap::new(),
        };
        themes.push((
            format!("{background:06x}"),
            Theme::chosen(Palette::Imported, Some(&custom)),
        ));
    }
    themes
}

#[test]
fn issue_61_changed_rows_stand_out_and_their_code_reads_in_every_theme() {
    let patch = b"@@ -1,2 +1,2 @@\n-let a = 0;\n+let a = 1;\n let b = 2;\n";
    let diff = parse(&diff_output("diff", false, patch), b"src/a.rs")
        .unwrap_or_else(|error| panic!("{error}"));
    let [_, removed, added, context] = &diff.lines[..] else {
        panic!("{diff:?}");
    };
    assert_eq!(
        [removed.kind, added.kind, context.kind],
        [Kind::Removed, Kind::Added, Kind::Context]
    );
    for (name, theme) in themes() {
        let colors = Colors::new(&theme);
        let ground = |line: &super::super::diff::Line| colors.row(line.kind).ground;
        assert_eq!(ground(context), theme.background, "{name}");
        for row in [removed, added] {
            let ratio = contrast(ground(row), theme.background);
            assert!(ratio >= 1.3, "{name} {:?}: {ratio}", row.kind);
        }
        let ratio = contrast(ground(removed), ground(added));
        assert!(ratio >= 1.3, "{name} + against -: {ratio}");
        for line in [removed, added, context] {
            let row = colors.row(line.kind);
            let inks = [
                row.text,
                row.quiet,
                row.token(Token::Comment),
                row.token(Token::Keyword),
                row.token(Token::Number),
                row.token(Token::String),
            ];
            for ink in inks {
                let ratio = contrast(ink, row.ground);
                assert!(ratio >= 4.5, "{name} {:?} {ink:06x}: {ratio}", line.kind);
            }
        }
        // `let` and `1`, as the line itself names them.
        let [(keyword, let_token), (number, one_token)] = &added.tokens[..] else {
            panic!("{:?}", added.tokens);
        };
        assert_eq!(&added.text[keyword.clone()], "let");
        assert_eq!(&added.text[number.clone()], "1");
        let row = colors.row(added.kind);
        assert_ne!(row.token(*let_token), row.token(*one_token), "{name}");
        assert_ne!(row.token(*let_token), row.text, "{name}");
    }
}

/// Issue 62: a chosen row is seen as one, and its code still reads.
#[test]
fn issue_62_chosen_rows_stand_out_and_read_in_every_theme() {
    for (name, theme) in themes() {
        let colors = Colors::new(&theme);
        let chosen = colors.selected(&theme);
        for kind in [Kind::Added, Kind::Context, Kind::Removed] {
            let row = chosen.row(kind);
            let ratio = contrast(row.ground, colors.row(kind).ground);
            assert!(ratio >= 1.5, "{name} {kind:?}: {ratio}");
            for ink in [
                row.text,
                row.quiet,
                row.token(Token::Comment),
                row.token(Token::Keyword),
                row.token(Token::Number),
                row.token(Token::String),
            ] {
                let ratio = contrast(ink, row.ground);
                assert!(ratio >= 4.5, "{name} {kind:?} {ink:06x}: {ratio}");
            }
        }
    }
}
