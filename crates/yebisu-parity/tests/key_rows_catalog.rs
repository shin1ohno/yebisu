//! The key catalog: yebisu's 23 keys as they were before the bar could be
//! changed, and the extra keys that no default surface shows.
use std::collections::BTreeSet;
use yebisu_parity::key_rows::{
    Entry, KeyRows, Mods, Surface, Zone,
    catalog::{self, Action, Slot},
};

type Row = (
    u32,
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
    Action,
);

/// crates/yebisu/src/shell/key_band/keys.rs at 2c5fd08, written out again.
const TODAY: [Row; 23] = [
    (0, "ctrl", "ctrl", None, "Control", Action::Control),
    (1, "alt", "alt", Some("option"), "Alt", Action::Alt),
    (
        2,
        "esc",
        "esc",
        Some("escape"),
        "Escape",
        Action::Key("escape"),
    ),
    (
        3,
        "tab",
        "tab",
        Some("arrow.right.to.line"),
        "Tab",
        Action::Key("tab"),
    ),
    (4, "backtick", "`", None, "Backtick", Action::Text("`")),
    (5, "caret", "^", None, "Caret", Action::Text("^")),
    (6, "backslash", "\\", None, "Backslash", Action::Text("\\")),
    (
        7,
        "bracket-left",
        "[",
        None,
        "Left bracket",
        Action::Text("["),
    ),
    (
        8,
        "bracket-right",
        "]",
        None,
        "Right bracket",
        Action::Text("]"),
    ),
    (9, "less", "<", None, "Less than", Action::Text("<")),
    (10, "greater", ">", None, "Greater than", Action::Text(">")),
    (
        11,
        "left",
        "←",
        Some("arrowtriangle.left"),
        "Left arrow",
        Action::Key("left"),
    ),
    (
        12,
        "up",
        "↑",
        Some("arrowtriangle.up"),
        "Up arrow",
        Action::Key("up"),
    ),
    (
        13,
        "down",
        "↓",
        Some("arrowtriangle.down"),
        "Down arrow",
        Action::Key("down"),
    ),
    (
        14,
        "right",
        "→",
        Some("arrowtriangle.right"),
        "Right arrow",
        Action::Key("right"),
    ),
    (15, "cmd", "⌘", Some("command"), "Command", Action::Command),
    (
        16,
        "paste",
        "Paste",
        Some("doc.on.clipboard"),
        "Paste",
        Action::Paste,
    ),
    (
        17,
        "prefix",
        "prefix",
        Some("command.square"),
        "Herdr prefix",
        Action::Prefix,
    ),
    (18, "pipe", "|", None, "Vertical bar", Action::Text("|")),
    (19, "tilde", "~", None, "Tilde", Action::Text("~")),
    (20, "slash", "/", None, "Slash", Action::Text("/")),
    (21, "minus", "-", None, "Hyphen", Action::Text("-")),
    (
        22,
        "hide",
        "",
        Some("keyboard.chevron.compact.down"),
        "Hide keyboard",
        Action::Hide,
    ),
];

#[test]
fn todays_keys_keep_their_ids_names_labels_symbols_and_actions() {
    assert_eq!(catalog::ALL.len(), 23);
    for ((id, name, label, symbol, spoken, action), key) in TODAY.into_iter().zip(&catalog::ALL) {
        assert_eq!(key.name, name);
        assert_eq!(key.label, label, "{name}");
        assert_eq!(key.symbol, symbol, "{name}");
        assert_eq!(key.accessibility_label, spoken, "{name}");
        assert_eq!(key.action, action, "{name}");
        assert_eq!(catalog::by_id(id), Some(key), "{name}");
    }
    let order: Vec<_> = catalog::band_order().map(|key| key.name).collect();
    assert_eq!(order, TODAY.map(|row| row.1));
}

#[test]
fn todays_tables_are_the_same() {
    use Slot::{Arrows, Key as K, More};
    assert_eq!(
        catalog::ROW,
        [
            K(0),
            K(1),
            K(2),
            K(3),
            K(4),
            K(5),
            K(6),
            K(7),
            K(8),
            K(9),
            K(10),
            Arrows,
            K(15),
            More,
            K(22)
        ]
    );
    assert_eq!(catalog::ROW_MENU, [16, 17, 18, 19, 20, 21]);
    assert_eq!(catalog::BAR_LEADING, [[K(0), K(1), K(2), K(3)]]);
    let trailing: [&[Slot]; 3] = [&[Arrows], &[K(15)], &[More]];
    assert_eq!(catalog::BAR_TRAILING, trailing);
    assert_eq!(
        catalog::BAR_MENU,
        [4, 5, 6, 7, 8, 9, 10, 16, 17, 18, 19, 20, 21, 22]
    );
    assert_eq!(catalog::ARROWS, [12, 13, 11, 14]);
    assert_eq!(catalog::MENU_START, 16);
    assert_eq!(
        (catalog::ARROWS_NAME, catalog::ARROWS_LABEL),
        ("arrows", "Arrow keys")
    );
    assert_eq!(
        (
            catalog::MORE_NAME,
            catalog::MORE_TITLE,
            catalog::MORE_SYMBOL,
            catalog::MORE_LABEL
        ),
        ("more", "⋯", "ellipsis.circle", "More keys")
    );
}

/// The extra keys start at 100, so the old ids never move.
#[test]
fn extra_keys_have_ids_from_100_and_are_on_no_default_surface() {
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    let expected = [
        (100, "page-up", Action::Key("pageup")),
        (101, "page-down", Action::Key("pagedown")),
        (102, "home", Action::Key("home")),
        (103, "end", Action::Key("end")),
        (104, "enter", Action::Key("enter")),
        (105, "forward-delete", Action::Key("delete")),
        (106, "f1", Action::Key("f1")),
        (107, "f2", Action::Key("f2")),
        (108, "f3", Action::Key("f3")),
        (109, "f4", Action::Key("f4")),
        (110, "f5", Action::Key("f5")),
        (111, "f6", Action::Key("f6")),
        (112, "f7", Action::Key("f7")),
        (113, "f8", Action::Key("f8")),
        (114, "f9", Action::Key("f9")),
        (115, "f10", Action::Key("f10")),
        (116, "f11", Action::Key("f11")),
        (117, "f12", Action::Key("f12")),
        (118, "shift-tab", Action::Chord("tab", shift)),
        (119, "compose", Action::Compose),
        (120, "shift", Action::Shift),
    ];
    assert_eq!(catalog::EXTRA.len(), expected.len());
    let rows = KeyRows::default();
    for (id, name, action) in expected {
        let found = catalog::by_id(id).map(|key| (key.name, key.action));
        assert_eq!(found, Some((name, action)));
        for surface in Surface::ALL {
            assert!(rows.available(surface).contains(&Entry::Builtin(id)));
            for zone in [Zone::Keys, Zone::Menu] {
                assert!(!rows.entries(surface, zone).contains(&Entry::Builtin(id)));
            }
        }
    }
    for id in [23, 99, 121, 999, 1000, u32::MAX - 1, u32::MAX] {
        assert_eq!(catalog::by_id(id), None, "{id}");
    }
}

/// Names are what the file stores, so two keys must never share one.
#[test]
fn every_name_is_unique_and_none_reads_as_another_kind_of_entry() {
    let mut names = BTreeSet::from([catalog::ARROWS_NAME, catalog::MORE_NAME]);
    for key in catalog::ALL.iter().chain(&catalog::EXTRA) {
        assert!(names.insert(key.name), "{}", key.name);
        assert!(!key.name.contains(':'), "{}", key.name);
        assert!(!key.accessibility_label.is_empty(), "{}", key.name);
        assert!(
            !key.label.is_empty() || key.symbol.is_some(),
            "{}",
            key.name
        );
    }
    assert_eq!(names.len(), 46);
}
