use super::{Bold, Colours, HostTheme, Imported, patch_local, read_local};
use crate::theme::Theme;
use serde_json::{Value, json};
use std::sync::Arc;

fn chosen(change: impl FnOnce(&mut Colours)) -> HostTheme {
    let mut colours = Colours::default();
    change(&mut colours);
    HostTheme {
        selected: true,
        palette: Some(Arc::new(Imported::new("studio", colours))),
    }
}

fn saved(theme: &HostTheme) -> Value {
    let mut document = json!({"version": 1});
    if let Some(object) = document.as_object_mut() {
        patch_local(object, theme);
    }
    document
}

#[test]
fn every_colour_survives_and_the_largest_palette_stays_small() {
    let ansi = chosen(|colours| {
        colours.palette[1] = 0x010203;
        colours.cursor = Some(0x000001);
        colours.bold = Some(Bold::Bright);
    });
    let full = chosen(|colours| {
        colours.palette = [0xfedcba; Theme::PALETTE];
        colours.bold = Some(Bold::Colour(0x0a0b0c));
        colours.selection_background = Some(0x111111);
        colours.selection_foreground = Some(0x222222);
    });
    for (theme, limit) in [(ansi, 400), (full, 1900)] {
        let document = saved(&theme);
        assert_eq!(read_local(&document), theme);
        assert!(document.to_string().len() < limit, "{document}");
    }
}

#[test]
fn a_host_name_is_bounded_and_carries_no_control_characters() {
    let imported = Imported::new(&format!("a\u{1b}\n{}", "é".repeat(200)), Colours::default());
    assert_eq!(imported.host.chars().count(), 64);
    assert!(!imported.host.chars().any(char::is_control));
}

#[test]
fn damaged_or_unknown_data_means_no_palette_and_is_not_erased() {
    let good = saved(&chosen(|_| {}));
    for (key, value) in [
        ("palette", json!("12")),
        ("palette", json!("g".repeat(96))),
        ("palette", json!("é".repeat(48))),
        ("background", json!("#ffffff")),
        ("foreground", json!(5)),
        ("cursor", json!("red")),
        ("bold", json!({})),
        ("host", json!("")),
        ("host", json!("a\u{7}")),
        ("host", json!("x".repeat(65))),
        ("selected", json!("yes")),
    ] {
        let mut damaged = good.clone();
        damaged["ghostty_theme"][key] = value;
        assert_eq!(read_local(&damaged), HostTheme::default(), "{damaged}");
        let before = damaged.clone();
        if let Some(object) = damaged.as_object_mut() {
            patch_local(object, &HostTheme::default());
        }
        assert_eq!(damaged, before);
    }
    for document in [json!({}), json!({"ghostty_theme": 7}), json!([])] {
        assert_eq!(read_local(&document), HostTheme::default());
    }
}
