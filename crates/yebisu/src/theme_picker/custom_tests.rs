//! Reading a desktop theme's JSON as untrusted bytes.
use super::{CustomTheme, Error, LIMIT};
use crate::{terminal::color, theme::Theme, theme_picker::Palette};
use serde_json::{Value, json};

fn parse(document: &Value) -> Result<CustomTheme, Error> {
    CustomTheme::parse(document.to_string().as_bytes())
}

fn built(document: &Value) -> Theme {
    let theme = parse(document).unwrap_or_else(|e| panic!("{e}"));
    Theme::chosen(Palette::Imported, Some(&theme))
}

/// A cell's colour by palette number, as Herdr sends it.
fn indexed(index: u32, theme: &Theme) -> u32 {
    color(0x0100_0000 | index, 0xdead, theme)
}

#[test]
fn issue_197_a_theme_changes_any_of_the_256_terminal_colors() {
    let theme = built(&json!({"palette": {"16": "#162200", "22": "#10301a"}}));
    assert_eq!(indexed(16, &theme), 0x162200);
    assert_eq!(indexed(22, &theme), 0x10301a);
    let stock = Theme::default();
    for index in (0..256).filter(|index| ![16, 22].contains(index)) {
        assert_eq!(indexed(index, &theme), indexed(index, &stock), "{index}");
    }
    assert_eq!(indexed(17, &theme), 0x00005f);
    // Every number at once, the last included.
    let all: serde_json::Map<_, _> = (0..256u32)
        .map(|index| (index.to_string(), format!("#{:06x}", index * 257).into()))
        .collect();
    let theme = built(&json!({"palette": all}));
    for index in 0..256 {
        assert_eq!(indexed(index, &theme), index * 257);
    }
}

#[test]
fn a_wrong_theme_is_refused_by_its_key() {
    let index = |text: &str| Error::Index(text.into());
    let color = |text: &str| Error::Color(text.into());
    for (document, expected) in [
        (json!({"palette": {"256": "#000000"}}), index("256")),
        (json!({"palette": {"-1": "#000000"}}), index("-1")),
        (json!({"palette": {"+1": "#000000"}}), index("+1")),
        (json!({"palette": {"016": "#000000"}}), index("016")),
        (json!({"palette": {"1": "#00000"}}), color("palette.1")),
        (json!({"palette": {"1": 5}}), color("palette.1")),
        (json!({"palette": ["#000000"]}), Error::Palette),
        (json!({"background": "red"}), color("background")),
        (json!({"background": "2e3440"}), color("background")),
        (json!({"background": "#+e3440"}), color("background")),
        (json!({"selection": "#ééé"}), color("selection")),
        (json!({"cursor": null}), color("cursor")),
        (json!({"ansi": ["#000000"]}), Error::Ansi),
        (json!({"ansi": vec!["#00000g"; 16]}), color("ansi[0]")),
        (json!({}), Error::NoColors),
        (json!({"name": "x", "colors": {}}), Error::NoColors),
        (json!(["#000000"]), Error::NotJson),
    ] {
        assert_eq!(parse(&document), Err(expected), "{document}");
    }
    assert_eq!(CustomTheme::parse(b"{\"background\":"), Err(Error::NotJson));
    assert_eq!(CustomTheme::parse(&[0xff, 0xfe]), Err(Error::NotJson));
    let deep = "[".repeat(LIMIT);
    assert_eq!(CustomTheme::parse(deep.as_bytes()), Err(Error::NotJson));
    let large = vec![b' '; LIMIT + 1];
    assert_eq!(CustomTheme::parse(&large), Err(Error::TooLarge));
    assert_eq!(
        Error::Color("background".into()).to_string(),
        "\"background\" is not a colour like #2e3440"
    );
}

#[test]
fn a_name_and_a_wrong_number_are_shown_without_control_characters() {
    let named = |name: &str| {
        let theme = parse(&json!({"name": name, "background": "#000000"}));
        theme.unwrap_or_else(|e| panic!("{e}")).name
    };
    assert_eq!(named("Nord"), "Nord");
    assert_eq!(named(" 北\u{202e}欧\u{7}\n"), "北欧");
    assert_eq!(named("\u{1b}\u{feff}"), "Imported theme");
    assert_eq!(named(&"n".repeat(500)).len(), 64);
    let long = format!("\u{1b}{}", "9".repeat(5000));
    let refused = parse(&json!({"palette": {long: "#000000"}}));
    assert_eq!(refused, Err(Error::Index("9".repeat(16))));
}

#[test]
fn a_color_not_given_follows_the_ones_that_are() {
    let theme = built(&json!({"foreground": "#101010", "background": "#fafafa"}));
    assert_eq!((theme.cursor, theme.bold), (0x101010, Some(0x101010)));
    assert_eq!(theme.primary, Theme::default().primary);
    let theme = built(&json!({
        "background": "#010101", "foreground": "#020202", "cursor": "#030303",
        "bold": "#040404", "muted": "#050505", "primary": "#060606", "selection": "#070707"
    }));
    let roles = [
        theme.background,
        theme.foreground,
        theme.cursor,
        theme.muted,
        theme.primary,
    ];
    assert_eq!(roles, [0x010101, 0x020202, 0x030303, 0x050505, 0x060606]);
    assert_eq!(theme.bold, Some(0x040404));
    assert_eq!(theme.terminal_selection(), 0x070707);
}

#[test]
fn an_imported_theme_colors_only_its_own_choice() {
    let theme = parse(&json!({"background": "#010203"})).unwrap_or_else(|e| panic!("{e}"));
    for palette in [Palette::OwnerDefault, Palette::HighContrast] {
        assert!(Theme::chosen(palette, Some(&theme)) == Theme::from_palette(palette));
    }
    assert!(Theme::chosen(Palette::Imported, None) == Theme::default());
}
