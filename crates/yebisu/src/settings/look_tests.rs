//! The look settings in the file and in the drawn app.
use super::{Corners, InterfaceText, Key, Look};
use crate::{
    layout::SidebarSide,
    settings::{
        SettingsHost, Values, store,
        tests::{directory, wait},
    },
    shell::{
        style::{radius, text},
        text_size::drawn,
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path};

const KEYS: [&str; 3] = ["sidebar_side", "interface_text_size", "corner_radius"];

fn write(root: &Path, look: &[(&str, Value)]) {
    let mut document = json!({"version":1,"language":"en-US","compact":true,
        "terminal_priority":false,"board_hidden":false,"terminal_font_size":15.0});
    for (key, value) in look {
        document[*key] = value.clone();
    }
    fs::create_dir_all(root).unwrap_or_else(|e| panic!("create {root:?}: {e}"));
    fs::write(root.join("yebisu-settings.json"), document.to_string())
        .unwrap_or_else(|e| panic!("write settings: {e}"));
}

fn stored(root: &Path) -> Value {
    let bytes = fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{e}"))
}

fn load(root: &Path) -> Values {
    store::load(root).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn issue_684_corners_follow_the_stored_multiplier() {
    for (value, sheet, control) in [
        (Some(json!(0.0)), 0., 0.),
        (Some(json!(0.5)), 9., 4.),
        (None, 18., 8.),
        // Not offered: as designed, and nothing else is lost.
        (Some(json!(1.5)), 18., 8.),
        (Some(json!(-1)), 18., 8.),
        (Some(json!("0")), 18., 8.),
    ] {
        let root = directory(&format!("corners-{value:?}").replace(['"', '.', ' '], "_"));
        let look: Vec<_> = value
            .clone()
            .map(|value| ("corner_radius", value))
            .into_iter()
            .collect();
        write(&root, &look);
        let values = load(&root);
        assert!(values.compact, "{value:?}");
        values.look.apply_to_frame();
        let drawn = [radius::SHEET, radius::CONTROL].map(|points| f32::from(radius::of(points)));
        assert_eq!(drawn, [sheet, control], "{value:?}");
        store::save(&root, &values).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(load(&root).look, values.look, "{value:?}");
        let _ = fs::remove_dir_all(root);
    }
}

/// Whether the rest of a `.rounded` call draws a corner the setting cannot
/// change. Circles, half-height badges and the bar on a divider stay round.
fn fixed(call: &str) -> bool {
    let presets = ["_xs(", "_sm(", "_md(", "_lg(", "_xl(", "_2xl(", "_3xl("];
    presets.iter().any(|preset| call.starts_with(preset))
        || (call.starts_with("(px(") && !call.starts_with("(px(2.))"))
            && !call.starts_with("(px(metrics.badge_height/2.)")
        || call.starts_with("(rems(")
}

/// A view that rounds a corner without `radius::of` would stay round.
#[test]
fn issue_684_no_view_draws_a_radius_past_the_setting() {
    fn visit(directory: &Path, found: &mut Vec<String>, seen: &mut usize) {
        for entry in fs::read_dir(directory).unwrap_or_else(|e| panic!("{e}")) {
            let path = entry.unwrap_or_else(|e| panic!("{e}")).path();
            let name = path.to_string_lossy().into_owned();
            if path.is_dir() {
                // The spike is a QA screen with its own corners, like app.rs's
                // first one below.
                if !name.ends_with("tests") && !name.ends_with("settings_spike") {
                    visit(&path, found, seen);
                }
            } else if name.ends_with(".rs")
                && !name.ends_with("tests.rs")
                && !name.ends_with("src/app.rs")
            {
                let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
                *seen += source.matches("radius::of(").count();
                // One line whatever rustfmt made of it.
                let code: String = source.split_whitespace().collect();
                let fixed = code.split(".rounded").skip(1).filter(|call| fixed(call));
                found.extend(fixed.map(|call| {
                    let call: String = call.chars().take(40).collect();
                    format!("{name}: .rounded{call}")
                }));
            }
        }
    }
    let (mut found, mut seen) = (Vec::new(), 0);
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    visit(&source, &mut found, &mut seen);
    assert!(seen > 40, "only {seen} radii found");
    assert_eq!(found, Vec::<String>::new(), "draw it with radius::of(..)");
}

#[test]
fn issue_882_interface_text_grows_without_the_terminal() {
    let size = |points| f32::from(drawn(points));
    let designed = [
        text::BASE,
        text::NAME,
        text::SECONDARY,
        text::SMALL,
        text::SHEET_TITLE,
        text::PAGE_TITLE,
    ];
    Look::default().apply_to_frame();
    assert_eq!(designed.map(size), designed, "the default draws the design");

    let root = directory("interface-text");
    write(&root, &[("interface_text_size", json!(16))]);
    let values = load(&root);
    values.look.apply_to_frame();
    assert_eq!(size(text::BASE), 16.);
    assert!((size(text::NAME) - 17.23).abs() < 0.01);
    assert_eq!(values.font.metrics(values.compact).0, 15.);
    store::save(&root, &values).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(load(&root), values);

    // Smaller text keeps the 11 pt floor.
    let small = InterfaceText::from_points(11.).unwrap_or_else(|| panic!("11 is offered"));
    let look = Look {
        interface_text: small,
        ..Look::default()
    };
    look.apply_to_frame();
    assert_eq!([text::BASE, text::SMALL].map(size), [11., 11.]);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_look_value_not_offered_loads_the_default_and_keeps_the_rest() {
    let root = directory("look-invalid");
    for value in [
        Value::Null,
        json!([]),
        json!({"a": 1}),
        json!("up"),
        json!(1e300),
        json!(-3),
        json!(true),
    ] {
        write(&root, &KEYS.map(|key| (key, value.clone())));
        let loaded = load(&root);
        assert_eq!(loaded.look, Look::default(), "{value}");
        assert!(loaded.compact && loaded.font.size == Some(15.), "{value}");
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn defaults_are_not_written() {
    let root = directory("look-defaults");
    write(&root, &KEYS.map(|key| (key, json!("other"))));
    store::save(&root, &Values::default()).unwrap_or_else(|e| panic!("{e}"));
    for key in KEYS {
        assert_eq!(stored(&root).get(key), None, "{key}");
    }
    let _ = fs::remove_dir_all(root);
}

/// Each key alone: the choice made before the file is read wins, also when it
/// is the default already shown, and the other keys load.
#[test]
fn a_look_chosen_before_the_file_loads_wins_for_that_key_only() {
    let saved = Look {
        sidebar_side: SidebarSide::Right,
        interface_text: InterfaceText::from_points(17.).unwrap_or_default(),
        corners: Corners::SQUARE,
        ..Look::default()
    };
    let root = directory("look-before-load");
    for key in [Key::SidebarSide, Key::InterfaceText, Key::Corners] {
        let values = Values {
            look: saved.clone(),
            ..Values::default()
        };
        store::save(&root, &values).unwrap_or_else(|e| panic!("{e}"));
        let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        let draft = host.draft.clone();
        host.edit_look(draft, key);
        wait(&mut host, SettingsHost::ready);
        let mut expected = saved.clone();
        match key {
            Key::SidebarSide => expected.sidebar_side = SidebarSide::Left,
            Key::InterfaceText => expected.interface_text = InterfaceText::default(),
            Key::Corners => expected.corners = Corners::ROUND,
        }
        assert_eq!(host.draft.look, expected, "{key:?}");
        assert_eq!(load(&root).look, expected, "{key:?}");
    }
    let _ = fs::remove_dir_all(root);
}
