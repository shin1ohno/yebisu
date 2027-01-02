//! What each surface draws: today's keys without a file, custom keys after.
use yebisu_parity::{
    Result,
    key_rows::{
        Button, Draft, EDIT_ID, Edit, Entry, Item, KeyRows, MORE_ID, Mods, Sends, Surface,
        SurfaceView, Zone, catalog::Action, view,
    },
};

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
};

fn names(items: &[Item]) -> Vec<&str> {
    items
        .iter()
        .map(|item| match item {
            Item::Key(button) => button.name.as_ref(),
            Item::Arrows(_) => "arrows",
            Item::More => "more",
        })
        .collect()
}

fn groups(groups: &[Vec<Item>]) -> Vec<Vec<&str>> {
    groups.iter().map(|group| names(group)).collect()
}

fn menu(view: &SurfaceView) -> Vec<&str> {
    view.menu
        .iter()
        .map(|button| button.name.as_ref())
        .collect()
}

fn selected(view: &SurfaceView) -> Vec<&str> {
    view.items()
        .filter_map(|item| match item {
            Item::Key(button) if button.selected => Some(button.name.as_ref()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_default_row_is_todays_row() {
    let row = view(&KeyRows::default(), Surface::Row, NONE);
    assert_eq!(
        groups(&row.leading),
        [[
            "ctrl",
            "alt",
            "esc",
            "tab",
            "backtick",
            "caret",
            "backslash",
            "bracket-left",
            "bracket-right",
            "less",
            "greater",
            "arrows",
            "cmd",
            "more",
            "hide"
        ]]
    );
    assert!(row.trailing.is_empty());
    assert_eq!(
        menu(&row),
        ["paste", "prefix", "pipe", "tilde", "slash", "minus"]
    );
}

#[test]
fn the_default_shortcuts_bar_is_todays_bar() {
    let bar = view(&KeyRows::default(), Surface::Bar, NONE);
    assert_eq!(groups(&bar.leading), [["ctrl", "alt", "esc", "tab"]]);
    assert_eq!(groups(&bar.trailing), [["arrows"], ["cmd"], ["more"]]);
    assert_eq!(
        menu(&bar),
        [
            "backtick",
            "caret",
            "backslash",
            "bracket-left",
            "bracket-right",
            "less",
            "greater",
            "paste",
            "prefix",
            "pipe",
            "tilde",
            "slash",
            "minus",
            "hide"
        ]
    );
}

#[test]
fn the_default_compact_row_is_todays_two_groups() {
    let compact = view(&KeyRows::default(), Surface::Compact, NONE);
    assert_eq!(
        groups(&compact.leading),
        [
            vec![
                "ctrl",
                "alt",
                "esc",
                "tab",
                "backtick",
                "caret",
                "backslash",
                "bracket-left",
                "bracket-right",
                "less",
                "greater",
                "left",
                "up",
                "down",
                "right",
                "cmd"
            ],
            vec!["paste", "prefix", "pipe", "tilde", "slash", "minus", "hide"]
        ]
    );
    assert!(compact.trailing.is_empty() && compact.menu.is_empty());
}

/// Each surface has each of the 23 ids once, the arrow key's four included.
#[test]
fn every_id_is_on_every_default_surface_once() {
    for surface in Surface::ALL {
        let view = view(&KeyRows::default(), surface, NONE);
        let mut ids: Vec<u32> = view.menu.iter().map(|button| button.id).collect();
        for item in view.items() {
            match item {
                Item::Key(button) => ids.push(button.id),
                Item::Arrows(arrows) => {
                    assert_eq!(arrows.each_ref().map(|button| button.id), [12, 13, 11, 14]);
                    ids.extend(arrows.iter().map(|button| button.id));
                }
                Item::More => {}
            }
        }
        ids.sort_unstable();
        assert_eq!(ids, (0..=22).collect::<Vec<_>>(), "{surface:?}");
    }
    assert_eq!((MORE_ID, EDIT_ID), (u32::MAX, u32::MAX - 1));
}

#[test]
fn a_latch_is_drawn_on_its_own_keys() {
    let on = |ctrl, alt, cmd| Mods {
        ctrl,
        alt,
        cmd,
        shift: false,
    };
    for (latch, names) in [
        (on(true, false, true), &["ctrl", "cmd"][..]),
        (on(false, true, false), &["alt"]),
        (on(false, false, true), &["cmd"]),
        (NONE, &[]),
    ] {
        for surface in Surface::ALL {
            let view = view(&KeyRows::default(), surface, latch);
            assert_eq!(selected(&view), names, "{surface:?}");
        }
    }
}

/// The compact row's widths: 44 pt for one character, 48 for an arrow, 52
/// for a word, and more only for a label longer than today's longest.
#[test]
fn todays_widths_stay_and_a_long_label_gets_room() -> Result<()> {
    let mut rows = KeyRows::default();
    let width = |rows: &KeyRows, entry| {
        let button: Option<Button> = rows.button(entry, NONE);
        button.map(|button| button.width())
    };
    for (id, expected) in [
        (0, 52.),
        (4, 44.),
        (11, 48.),
        (14, 48.),
        (15, 44.),
        (17, 52.),
        (22, 52.),
    ] {
        assert_eq!(width(&rows, Entry::Builtin(id)), Some(expected), "{id}");
    }
    for (label, expected) in [
        ("R", 44.),
        ("あ", 44.),
        ("👨‍👩‍👧", 44.),
        ("st", 52.),
        ("status", 52.),
        ("history", 64.),
        ("コミット", 76.),
    ] {
        let draft = Draft {
            label: label.into(),
            name: String::new(),
            sends: Sends::Chord("ctrl+r".into()),
        };
        let id = rows.apply(Edit::AddCustom(draft))?.added();
        assert_eq!(
            id.and_then(|id| width(&rows, Entry::Custom(id))),
            Some(expected),
            "{label}"
        );
    }
    assert_eq!(width(&rows, Entry::Arrows), None);
    assert_eq!(width(&rows, Entry::Custom(5)), None);
    Ok(())
}

#[test]
fn a_custom_key_is_drawn_with_its_own_label_and_name() -> Result<()> {
    let mut rows = KeyRows::default();
    rows.apply(Edit::AddCustom(Draft {
        label: "st".into(),
        name: "git status".into(),
        sends: Sends::Text {
            text: "git status".into(),
            enter: true,
        },
    }))?;
    rows.apply(Edit::Insert {
        surface: Surface::Row,
        entry: Entry::Custom(1000),
        zone: Zone::Menu,
        index: 0,
    })?;
    let row = view(&rows, Surface::Row, NONE);
    let button = row.menu.first().cloned();
    assert_eq!(
        button,
        Some(Button {
            id: 1000,
            name: "custom-1000".into(),
            label: "st".into(),
            symbol: None,
            accessibility_label: "git status".into(),
            action: Action::Custom(1000),
            selected: false,
        })
    );
    Ok(())
}

/// Without ⋯ the menu's keys are kept for the settings page, and the page
/// can tell that no one can reach them.
#[test]
fn a_surface_without_the_menu_key_says_so() -> Result<()> {
    let mut rows = KeyRows::default();
    assert!(!rows.menu_is_unreachable(Surface::Row));
    rows.apply(Edit::Remove {
        surface: Surface::Row,
        entry: Entry::More,
    })?;
    assert!(rows.menu_is_unreachable(Surface::Row));
    assert_eq!(view(&rows, Surface::Row, NONE).menu.len(), 6);
    assert!(!rows.menu_is_unreachable(Surface::Bar));
    assert!(!rows.menu_is_unreachable(Surface::Compact));
    Ok(())
}

/// An emptied surface draws nothing, not an empty group.
#[test]
fn an_emptied_surface_has_no_groups() -> Result<()> {
    let mut rows = KeyRows::default();
    for surface in Surface::ALL {
        for zone in [Zone::Keys, Zone::Menu] {
            for entry in rows.entries(surface, zone) {
                rows.apply(Edit::Remove { surface, entry })?;
            }
        }
        let view = view(&rows, surface, NONE);
        assert_eq!(view.items().count(), 0);
        assert!(view.leading.is_empty() && view.trailing.is_empty() && view.menu.is_empty());
    }
    Ok(())
}
