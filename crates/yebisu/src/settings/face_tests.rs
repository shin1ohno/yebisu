//! The terminal font's weights, features and cell width in the settings file,
//! and the faces the painter shapes from them.
use super::{
    SettingsHost, Values,
    font::{Key, TerminalFont},
    store,
    tests::{directory, wait},
    worker::Request,
};
use crate::{
    terminal::{BOLD, ITALIC},
    terminal_painter::TerminalPainter,
};
use gpui::{Font, FontStyle};
use serde_json::{Value, json};
use std::{fs, path::Path};

const FILE: &str = "yebisu-settings.json";

fn document(extra: Value) -> Value {
    let mut document = json!({"version":1,"language":"en-US","compact":false,
        "terminal_priority":false,"board_hidden":false});
    if let (Some(document), Some(extra)) = (document.as_object_mut(), extra.as_object()) {
        document.extend(extra.clone());
    }
    document
}

fn read(extra: Value) -> TerminalFont {
    TerminalFont::from_json(&document(extra)).unwrap_or_else(|e| panic!("{e}"))
}

fn refusal(extra: Value) -> String {
    match TerminalFont::from_json(&document(extra)) {
        Ok(font) => panic!("accepted {font:?}"),
        Err(error) => error.to_string(),
    }
}

/// The face a cell with `modifier` is shaped in, as the terminal view sets up its painter.
fn cell(font: &TerminalFont, modifier: u16) -> Font {
    let mut painter = TerminalPainter::default();
    painter.set_face_options(font.options());
    painter.font_for_modifier(&font.face(), modifier)
}

fn weights(font: &TerminalFont) -> (f32, f32) {
    (cell(font, 0).weight.0, cell(font, BOLD).weight.0)
}

fn load(root: &Path) -> Values {
    store::load(root).unwrap_or_else(|e| panic!("{e}"))
}

fn save(root: &Path, values: &Values) {
    store::save(root, values).unwrap_or_else(|e| panic!("{e}"));
}

fn write(root: &Path, document: &Value) {
    fs::create_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join(FILE), document.to_string()).unwrap_or_else(|e| panic!("{e}"));
}

fn text(root: &Path) -> String {
    fs::read_to_string(root.join(FILE)).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn issue_1250_a_chosen_weight_takes_effect_and_survives_a_restart() {
    let root = directory("weight");
    write(&root, &document(json!({"terminal_font_weight": 300})));
    let first = load(&root);
    save(&root, &first);
    let second = load(&root);
    for values in [&first, &second] {
        assert_eq!(values.font.weight, 300);
        assert_eq!(weights(&values.font), (300., 700.));
    }
    assert!(refusal(json!({"terminal_font_weight": 5000})).contains("terminal_font_weight"));
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn issue_134_text_weight_is_regular_until_another_is_chosen() {
    assert_eq!(
        weights(&read(json!({"terminal_font_weight": 300}))),
        (300., 700.)
    );
    assert_eq!(weights(&read(json!({}))), (400., 700.));
    for refused in [
        json!(1200),
        json!(99),
        json!("300"),
        json!(null),
        json!(-1),
        json!(70_000),
    ] {
        let error = refusal(json!({"terminal_font_weight": refused}));
        assert!(error.contains("invalid terminal font weight"), "{error}");
    }
}

#[test]
fn issue_1101_bold_text_has_a_weight_of_its_own() {
    let font = read(json!({"terminal_font_weight": 100, "terminal_bold_weight": 400}));
    assert_eq!(weights(&font), (100., 400.));
    let both = cell(&font, BOLD | ITALIC);
    assert_eq!((both.weight.0, both.style), (400., FontStyle::Italic));
    assert_eq!(cell(&font, ITALIC).weight.0, 100.);
    assert_eq!(weights(&read(json!({}))), (400., 700.));
    let error = refusal(json!({"terminal_bold_weight": 5000}));
    assert!(error.contains("terminal_bold_weight"), "{error}");

    let root = directory("bold-weight");
    let values = Values {
        font,
        ..Values::default()
    };
    save(&root, &values);
    assert_eq!(load(&root), values);
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn issue_579_font_features_reach_every_face_and_a_bad_tag_is_refused() {
    let tags = |font: &Font| font.features.tag_value_list().to_vec();
    let expected = [("cv02", 1), ("ss03", 1), ("calt", 0)].map(|(t, v)| (t.to_owned(), v));
    let font = read(json!({"terminal_font_features": ["cv02", "ss03", "-calt"]}));
    for modifier in [0, BOLD, ITALIC, BOLD | ITALIC] {
        assert_eq!(tags(&cell(&font, modifier)), expected);
    }
    // The text the owner composes is shaped in the same face.
    assert_eq!(
        read(json!({})).face(),
        gpui::font("SauceCodePro Nerd Font Mono")
    );
    let twice = read(json!({"terminal_font_features": ["zero", "-zero"]}));
    assert_eq!(tags(&twice.face()), [("zero".to_owned(), 0)]);

    let many = vec!["cv01"; 17];
    for refused in [
        json!(["toolongtag"]),
        json!(["cv0"]),
        json!(["--cv0"]),
        json!(["cv0é"]),
        json!([7]),
        json!("cv02"),
        json!(many),
    ] {
        let document = document(json!({"terminal_font_features": refused}));
        let root = directory("features");
        write(&root, &document);
        let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        wait(&mut host, SettingsHost::loaded);
        let error = host.error.clone().unwrap_or_default();
        assert!(error.contains("terminal_font_features"), "{error}");
        let mut values = Values::default();
        values.font.size = Some(20.);
        host.edit(values);
        host.flush();
        let (ack, handled) = std::sync::mpsc::sync_channel(1);
        host.sender
            .send(Request::Barrier(ack))
            .unwrap_or_else(|e| panic!("{e}"));
        handled
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(text(&root), document.to_string());
        fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn issue_171_cell_width_is_a_factor_kept_in_the_file() {
    let font = read(json!({"terminal_cell_width": 0.9}));
    assert_eq!(font.options().cell_width, 0.9);
    let root = directory("cell-width");
    save(
        &root,
        &Values {
            font: font.clone(),
            ..Values::default()
        },
    );
    assert!(text(&root).contains(r#""terminal_cell_width":0.9"#));
    assert_eq!(load(&root).font, font);
    // Every width a tap can choose is the same after a restart.
    for percent in TerminalFont::CELL_WIDTHS {
        let mut values = Values::default();
        values.font.cell_width = percent;
        save(&root, &values);
        assert_eq!(load(&root).font.cell_width, percent);
    }
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
    for refused in [
        json!(0.5),
        json!(1.4),
        json!(0),
        json!(-1),
        json!(1e300),
        json!("1"),
    ] {
        assert!(refusal(json!({"terminal_cell_width": refused})).contains("terminal_cell_width"));
    }
}

#[test]
fn defaults_add_nothing_to_the_file_and_going_back_removes_the_keys() {
    let root = directory("face-defaults");
    save(&root, &Values::default());
    let untouched = text(&root);
    for key in ["weight", "features", "cell_width"] {
        assert!(!untouched.contains(key), "{untouched}");
    }
    save(&root, &every_value());
    assert_ne!(text(&root), untouched);
    let mut values = every_value();
    values.font = TerminalFont::default();
    save(&root, &values);
    for key in ["weight", "features", "cell_width"] {
        assert!(!text(&root).contains(key));
    }
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

/// Every font value at its longest, and every other choice off its default.
pub(super) fn every_value() -> Values {
    let mut values = Values {
        font: TerminalFont {
            size: Some(47.123_456),
            family: "\"".repeat(128),
            fallbacks: vec!["\"".repeat(128); 7],
            cjk: Some("\"".repeat(128)),
            line_height: 1.95,
            weight: 900,
            bold_weight: Some(900),
            features: (0..16).map(|n| format!("-cv{n:02}")).collect(),
            cell_width: 129,
        },
        terminal_priority: true,
        ..Values::default()
    };
    for field in super::input_options::FIELDS {
        (field.set)(&mut values, !field.default);
    }
    values
}

#[test]
fn the_longest_font_values_leave_most_of_the_settings_file_free() {
    let root = directory("face-size");
    let mut values = every_value();
    // A list of families is only ever written by hand; the longest fits too.
    save(&root, &values);
    assert_eq!(load(&root), values);
    values.font.fallbacks.clear();
    save(&root, &values);
    assert_eq!(load(&root), values);
    let length = text(&root).len();
    assert!(length <= 2048, "{length} of 4,096 bytes");
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

/// Each value edited before the file was read wins, even when it is the
/// default already shown; the others come from the file.
#[test]
fn font_edits_before_the_first_load_win_one_by_one() {
    for key in [
        Key::Size,
        Key::Family,
        Key::Cjk,
        Key::LineHeight,
        Key::Weight,
        Key::BoldWeight,
        Key::Features,
        Key::CellWidth,
    ] {
        for explicit in [false, true] {
            let root = directory("face-before-load");
            let stored = every_value();
            save(&root, &stored);
            let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
            let mut values = host.draft.clone();
            let mut expected = stored.font.clone();
            let changed = TerminalFont {
                size: Some(20.),
                family: "Menlo".into(),
                fallbacks: vec!["Courier".into()],
                cjk: Some("Hiragino Sans".into()),
                line_height: 1.2,
                weight: 700,
                bold_weight: Some(400),
                features: vec!["zero".into()],
                cell_width: 90,
            };
            let source = if explicit {
                TerminalFont::default()
            } else {
                changed
            };
            for font in [&mut values.font, &mut expected] {
                match key {
                    Key::Size => font.size = source.size,
                    Key::Family => {
                        font.family = source.family.clone();
                        font.fallbacks = source.fallbacks.clone();
                    }
                    Key::Cjk => font.cjk = source.cjk.clone(),
                    Key::LineHeight => font.line_height = source.line_height,
                    Key::Weight => font.weight = source.weight,
                    Key::BoldWeight => font.bold_weight = source.bold_weight,
                    Key::Features => font.features = source.features.clone(),
                    Key::CellWidth => font.cell_width = source.cell_width,
                }
            }
            if explicit {
                host.edit_font(values, key);
            } else {
                host.edit(values);
            }
            wait(&mut host, SettingsHost::ready);
            assert_eq!(host.draft.font, expected, "{key:?} explicit={explicit}");
            assert_eq!(load(&root).font, expected);
            fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}
