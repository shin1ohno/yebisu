use super::{Feel, ScrollSpeed};
use crate::settings::input_options::Field;
use crate::settings::{SettingsHost, Values, store, tests::directory};
use std::fs;

/// The two-way choices that 2c5fd08 does not know.
const NEW: &[&Field] = &[
    &super::PAGE_KEYS,
    &super::TERMINAL_TAP,
    &crate::settings::sidebar_look::OPEN_SIDEBAR,
    &crate::settings::sidebar_look::WORKING_AGENTS,
];

/// Both choices come back as stored, one made before the file was read wins
/// over the file, and defaults are not written.
#[test]
fn the_feel_survives_a_restart_and_an_early_edit() {
    let root = directory("feel");
    let load = || store::load(&root).unwrap_or_else(|e| panic!("{e}"));
    let stored = Values {
        feel: Feel {
            scroll_speed: ScrollSpeed(75),
            tap_hides_keyboard: true,
            page_keys_scroll: true,
        },
        ..Values::default()
    };
    store::save(&root, &stored).unwrap_or_else(|e| panic!("{e}"));
    let read = || {
        let bytes = fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(read()["terminal_scroll_speed"], 0.75);
    assert_eq!(read()["terminal_tap"], "hide-keyboard");
    assert_eq!(read()["page_keys"], "scroll");
    assert_eq!(load(), stored);

    let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    let mut early = Values::default();
    early.feel.scroll_speed = ScrollSpeed(200);
    host.edit(early);
    crate::settings::tests::wait(&mut host, SettingsHost::ready);
    let mut expected = stored;
    expected.feel.scroll_speed = ScrollSpeed(200);
    assert_eq!(host.draft, expected);
    assert_eq!(load(), expected);

    store::save(&root, &Values::default()).unwrap_or_else(|e| panic!("{e}"));
    for key in ["page_keys", "terminal_scroll_speed", "terminal_tap"] {
        assert_eq!(read().get(key), None, "{key}");
    }
    // A number typed into the file counts; one that is no speed does not.
    for (value, percent) in [
        (serde_json::json!(0.6), 60),
        (serde_json::json!(0), 100),
        (serde_json::json!(-1), 100),
        (serde_json::json!(1000), 100),
        (serde_json::json!("fast"), 100),
    ] {
        let mut document = read();
        document["terminal_scroll_speed"] = value.clone();
        fs::write(root.join("yebisu-settings.json"), document.to_string())
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(load().feel.scroll_speed.percent(), percent, "{value}");
    }
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

/// As issue 937 asks of the font's keys: the owner moves between builds. The
/// choices of this file add keys of their own and leave every field that
/// 2c5fd08 reads as it was; what a later build may store in them is no error.
#[test]
fn an_older_build_still_reads_the_file() {
    let root = directory("feel-older");
    let file = root.join("yebisu-settings.json");
    let write = |values: &Values| {
        let _ = fs::remove_file(&file);
        store::save(&root, values).unwrap_or_else(|e| panic!("{e}"));
        let bytes = fs::read(&file).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_else(|e| panic!("{e}"))
    };
    let known = write(&Values::default());
    let mut chosen = Values::default();
    for field in NEW {
        (field.set)(&mut chosen, true);
    }
    chosen.feel.scroll_speed = ScrollSpeed(75);
    let mut document = write(&chosen);
    let fields = known.as_object().unwrap_or_else(|| panic!("{known}"));
    for (key, value) in fields {
        assert_eq!(&document[key], value, "{key}");
    }
    let added = document.as_object().map_or(0, serde_json::Map::len) - fields.len();
    assert_eq!(added, NEW.len() + 1);
    for unusable in [
        serde_json::json!("of-a-later-build"),
        serde_json::json!(true),
        serde_json::json!({"auto": 1}),
        serde_json::json!(null),
    ] {
        document[super::SCROLL_SPEED] = unusable.clone();
        for field in NEW {
            document[field.key] = unusable.clone();
        }
        fs::write(&file, document.to_string()).unwrap_or_else(|e| panic!("{e}"));
        let loaded = store::load(&root).unwrap_or_else(|e| panic!("{unusable}: {e}"));
        assert_eq!(loaded, Values::default(), "{unusable}");
    }
    fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}
