//! The imported theme's file beside the settings file.
use super::{FILE, load};
use crate::{
    settings::{
        SettingsHost, Values,
        look::Look,
        store,
        tests::{directory, wait},
    },
    theme_picker::{Palette, custom::CustomTheme},
};
use serde_json::json;
use std::{fs, path::Path, sync::Arc};

fn theme(document: &serde_json::Value) -> Arc<CustomTheme> {
    let theme = CustomTheme::parse(document.to_string().as_bytes());
    Arc::new(theme.unwrap_or_else(|e| panic!("{e}")))
}

/// Every one of the 256 colours, which the settings file has no room for.
fn full() -> Arc<CustomTheme> {
    let palette: serde_json::Map<_, _> = (0..256)
        .map(|index| (index.to_string(), "#a1b2c3".into()))
        .collect();
    theme(
        &json!({"name": "Full", "background": "#000001", "selection": "#434c5e",
        "palette": palette}),
    )
}

fn save(root: &Path, values: &Values) {
    store::save(root, values).unwrap_or_else(|e| panic!("{e}"));
}

fn imported(theme: Arc<CustomTheme>) -> Values {
    Values {
        theme: Palette::Imported,
        compact: true,
        look: Look {
            imported: Some(theme),
            ..Look::default()
        },
        ..Values::default()
    }
}

#[test]
fn issue_197_a_theme_with_every_color_survives_a_restart() {
    let root = directory("theme-full");
    let values = imported(full());
    save(&root, &values);
    assert_eq!(store::load(&root).unwrap_or_else(|e| panic!("{e}")), values);
    // The choice is separate: another theme keeps this one stored.
    let other = Values {
        theme: Palette::HighContrast,
        ..values.clone()
    };
    save(&root, &other);
    assert_eq!(store::load(&root).unwrap_or_else(|e| panic!("{e}")), other);
    let _ = fs::remove_dir_all(root);
}

/// A damaged theme file costs the theme only, and is left as it is.
#[test]
fn issue_197_a_malformed_theme_file_keeps_every_other_setting() {
    let root = directory("theme-damaged");
    save(&root, &imported(full()));
    for damaged in [
        r##"{"palette": {"256": "#000000"}}"##.to_owned(),
        r##"{"palette": {"16": "#16220"}}"##.to_owned(),
        "not json".to_owned(),
        " ".repeat(70_000),
    ] {
        fs::write(root.join(FILE), &damaged).unwrap_or_else(|e| panic!("{e}"));
        let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        wait(&mut host, SettingsHost::ready);
        assert_eq!(host.draft.look.imported, None);
        assert_eq!(host.draft.theme, Palette::Imported);
        assert!(host.draft.compact);
        let mut values = host.draft.clone();
        values.board_hidden ^= true;
        host.edit(values);
        wait(&mut host, SettingsHost::ready);
        assert_eq!(host.error, None);
        let kept = fs::read_to_string(root.join(FILE)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(kept, damaged);
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_theme_imported_before_the_files_load_wins() {
    let root = directory("theme-before-load");
    save(&root, &imported(full()));
    let newer = theme(&json!({"name": "Newer", "foreground": "#ffffff"}));
    let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    let mut values = host.draft.clone();
    values.look.imported = Some(newer.clone());
    host.edit(values);
    host.choose_theme(Palette::Imported);
    wait(&mut host, SettingsHost::ready);
    assert_eq!(load(&root), Some(newer));
    assert!(host.draft.compact);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn no_theme_file_is_made_without_an_import() {
    let root = directory("theme-none");
    save(&root, &Values::default());
    assert!(!root.join(FILE).exists());
    let _ = fs::remove_dir_all(root);
}
