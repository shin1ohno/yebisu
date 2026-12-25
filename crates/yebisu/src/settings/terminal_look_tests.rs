use super::{CursorStyle, TerminalLook};
use crate::settings::{SettingsHost, Values, font::TerminalFont, store, tests::directory};
use std::fs;

fn from(value: serde_json::Value) -> crate::Result<TerminalFont> {
    TerminalFont::from_json(&value)
}

fn fallbacks(font: &TerminalFont) -> Vec<String> {
    let face = font.face();
    let list = face
        .fallbacks
        .as_ref()
        .map(gpui::FontFallbacks::fallback_list);
    list.map(<[String]>::to_vec).unwrap_or_default()
}

fn error(result: crate::Result<TerminalFont>) -> String {
    match result {
        Ok(font) => panic!("accepted {font:?}"),
        Err(error) => error.to_string(),
    }
}

const BUNDLED: &str = "SauceCodePro Nerd Font Mono";

#[test]
fn issue_937_a_list_of_families_is_tried_in_order() {
    let font = from(serde_json::json!({"terminal_font_family": [BUNDLED, "Sarasa Mono SC"]}))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(font.family, BUNDLED);
    assert_eq!(fallbacks(&font), ["Sarasa Mono SC"]);
    // The bundled icons (#356) stay behind the names the person gave.
    let font = from(serde_json::json!({"terminal_font_family": ["Menlo", "Sarasa Mono SC"]}))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(fallbacks(&font), ["Sarasa Mono SC", BUNDLED]);
    let font = from(serde_json::json!({"terminal_font_family": BUNDLED}))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(font.face().fallbacks, None);
    for bad in [
        serde_json::json!([]),
        serde_json::json!(["Menlo", 7]),
        serde_json::json!(["Menlo", " "]),
        serde_json::json!(vec!["Menlo"; 9]),
    ] {
        let refused = error(from(serde_json::json!({"terminal_font_family": bad})));
        assert!(refused.contains("font family"), "{refused}");
    }
}

#[test]
fn issue_694_cjk_text_takes_the_family_the_person_chose() {
    let font = from(serde_json::json!({
        "terminal_font_family": "Menlo", "terminal_cjk_font_family": "Hiragino Sans"
    }))
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(font.face().family.as_ref(), "Menlo");
    // After the bundled face, so icons and symbols stay one cell wide.
    assert_eq!(fallbacks(&font), [BUNDLED, "Hiragino Sans"]);
    let bundled = from(serde_json::json!({"terminal_cjk_font_family": "Hiragino Sans"}))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(fallbacks(&bundled), ["Hiragino Sans"]);
    assert_eq!(TerminalFont::default().face().fallbacks, None);
    for bad in [serde_json::json!("x".repeat(200)), serde_json::json!(["a"])] {
        let font = from(serde_json::json!({"terminal_cjk_font_family": bad}));
        assert_eq!(font.unwrap_or_else(|e| panic!("{e}")).cjk, None);
    }
}

#[test]
fn issue_66_the_line_height_follows_its_setting() {
    let metrics = |value| {
        let font = from(value).unwrap_or_else(|e| panic!("{e}"));
        font.metrics(false)
    };
    assert_eq!(
        metrics(serde_json::json!({"terminal_line_height": 0.9})),
        (14., 18.)
    );
    assert_eq!(metrics(serde_json::json!({})), (14., 20.));
    for bad in [
        serde_json::json!(3.0),
        serde_json::json!(0.79),
        serde_json::json!("1"),
    ] {
        assert_eq!(
            metrics(serde_json::json!({"terminal_line_height": bad})),
            (14., 20.)
        );
    }
}

/// The owner moves between builds: one that knows a single family, as 2c5fd08,
/// refuses the whole file when `terminal_font_family` is no string.
#[test]
fn issue_937_an_older_build_still_reads_the_file() {
    let root = directory("look-older");
    let file = root.join("yebisu-settings.json");
    let stored = Values {
        font: TerminalFont {
            family: "Menlo".into(),
            fallbacks: vec!["Sarasa Mono SC".into(), "Iosevka".into()],
            ..TerminalFont::default()
        },
        ..Values::default()
    };
    store::save(&root, &stored).unwrap_or_else(|e| panic!("{e}"));
    let read = || {
        let bytes = fs::read(&file).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(read()["terminal_font_family"], "Menlo");
    let load = || store::load(&root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(), stored);
    // A list written by hand is read, and saved in the form both builds know.
    let mut listed = read();
    listed["terminal_font_family"] = serde_json::json!(["Menlo", "Sarasa Mono SC", "Iosevka"]);
    fs::write(&file, listed.to_string()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(), stored);
    store::save(&root, &load()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read()["terminal_font_family"], "Menlo");
    // Values of a later build that this one cannot use keep their defaults
    // and leave the rest of the file alone.
    let mut later = read();
    later["terminal_font_fallbacks"] = "auto".into();
    later["terminal_line_height"] = "auto".into();
    later["terminal_cjk_font_family"] = serde_json::json!(["a"]);
    fs::write(&file, later.to_string()).unwrap_or_else(|e| panic!("{e}"));
    let loaded = load().font;
    assert_eq!(
        (loaded.family.as_str(), loaded.line_height, loaded.cjk),
        ("Menlo", 1., None)
    );
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

/// Every key comes back as it was stored, a choice made before the file was
/// read wins over the file, and defaults leave the older keys only.
#[test]
fn the_looks_survive_a_restart_and_an_early_edit() {
    let root = directory("look");
    let stored = Values {
        font: TerminalFont {
            family: "Menlo".into(),
            fallbacks: vec!["Sarasa Mono SC".into()],
            cjk: Some("Hiragino Sans".into()),
            line_height: 0.9,
            ..TerminalFont::default()
        },
        terminal_look: TerminalLook {
            cursor: CursorStyle::Bar,
            cursor_blink: true,
            text_hidden: true,
        },
        ..Values::default()
    };
    store::save(&root, &stored).unwrap_or_else(|e| panic!("{e}"));
    let read = || {
        let bytes = fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(read()["terminal_line_height"], 0.9);
    let load = || store::load(&root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(), stored);

    let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    let mut early = Values::default();
    early.terminal_look.cursor = CursorStyle::Underline;
    early.font.line_height = 1.2;
    host.edit(early);
    crate::settings::tests::wait(&mut host, SettingsHost::ready);
    let mut expected = stored;
    expected.terminal_look.cursor = CursorStyle::Underline;
    expected.font.line_height = 1.2;
    assert_eq!(host.draft, expected);
    assert_eq!(load(), expected);

    store::save(&root, &Values::default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(), Values::default());
    let document = read();
    for key in [
        "terminal_font_fallbacks",
        "terminal_cjk_font_family",
        "terminal_line_height",
        "cursor_style",
        "cursor_blink",
        "terminal_text",
    ] {
        assert_eq!(document.get(key), None, "{key}");
    }
    assert_eq!(document["terminal_font_family"], BUNDLED);
    // A name a later build may store is no error here.
    let mut later = document;
    later["cursor_style"] = "beam-of-light".into();
    fs::write(root.join("yebisu-settings.json"), later.to_string())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load().terminal_look.cursor, CursorStyle::Block);
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}
