//! The key bar's file: what it holds, what is kept, and what is refused.
use serde_json::{Value, json};
use yebisu_parity::{
    Error, Result,
    key_rows::{
        Applied, Draft, Edit, Entry, KeyRows, Mods, Sends, Surface, Zone, decode, encode, press,
        view,
    },
};

use Entry::{Arrows, Builtin as B, Custom as C, More};

fn read(value: &Value) -> Result<KeyRows> {
    decode(value.to_string().as_bytes())
}

fn write(rows: &KeyRows) -> Result<Value> {
    serde_json::from_slice(&encode(rows)?).map_err(|_| Error::Invalid("the written file"))
}

fn study_file() -> Value {
    json!({
        "version": 1,
        "next_id": 1002,
        "custom": [
            {"id": 1000, "label": "⌃R", "name": "History", "chord": "ctrl+r"},
            {"id": 1001, "label": "st", "name": "git status", "text": "git status", "enter": true}
        ],
        "row": {"keys": ["ctrl", "custom:1000", "arrows", "more", "hide"], "menu": ["paste"]}
    })
}

#[test]
fn the_studys_example_reads_and_writes_back() -> Result<()> {
    let rows = read(&study_file())?;
    assert_eq!(
        rows.entries(Surface::Row, Zone::Keys),
        [B(0), C(1000), Arrows, More, B(22)]
    );
    assert_eq!(rows.entries(Surface::Row, Zone::Menu), [B(16)]);
    assert!(rows.is_default(Surface::Bar) && rows.is_default(Surface::Compact));
    assert_eq!(rows.custom(1000).map(|key| key.name()), Some("History"));
    assert_eq!(write(&rows)?, study_file());
    assert_eq!(decode(&encode(&rows)?)?, rows);
    Ok(())
}

#[test]
fn an_unchanged_bar_writes_no_surface() -> Result<()> {
    let empty = json!({"version": 1, "next_id": 1000, "custom": []});
    assert_eq!(write(&KeyRows::default())?, empty);
    assert_eq!(read(&json!({"version": 1}))?, KeyRows::default());
    assert_eq!(
        read(&json!({"version": 1, "row": null}))?,
        KeyRows::default()
    );
    Ok(())
}

/// A file that spells out today's keys is today's bar, as after an edit that
/// puts them back.
#[test]
fn a_file_with_todays_keys_is_the_default() -> Result<()> {
    let bar = json!({
        "keys": ["ctrl", "alt", "esc", "tab", "arrows", "cmd", "more"],
        "menu": ["backtick", "caret", "backslash", "bracket-left", "bracket-right", "less",
            "greater", "paste", "prefix", "pipe", "tilde", "slash", "minus", "hide"]
    });
    let mut rows = read(&json!({"version": 1, "bar": bar}))?;
    assert!(rows.is_default(Surface::Bar));
    assert_eq!(rows, KeyRows::default());
    let stay = Edit::Move {
        surface: Surface::Bar,
        entry: B(0),
        zone: Zone::Keys,
        index: 0,
    };
    assert_eq!(rows.apply(stay)?, Applied::Nothing);
    Ok(())
}

#[test]
fn every_key_and_every_edit_survives_the_file() -> Result<()> {
    let mut rows = KeyRows::default();
    for surface in Surface::ALL {
        for entry in rows.available(surface) {
            rows.apply(Edit::Insert {
                surface,
                entry,
                zone: Zone::Menu,
                index: 3,
            })?;
            assert_eq!(decode(&encode(&rows)?)?, rows);
        }
    }
    for (text, enter) in [("日本語\n🐑\t\"\\", false), ("مرحبا", true)] {
        rows.apply(Edit::AddCustom(Draft {
            label: "x".into(),
            name: String::new(),
            sends: Sends::Text {
                text: text.into(),
                enter,
            },
        }))?;
    }
    assert_eq!(decode(&encode(&rows)?)?, rows);
    Ok(())
}

/// A later build at the same version may add keys, actions and fields. This
/// build hides them, and writes them back after its own edits.
#[test]
fn what_this_build_does_not_know_is_hidden_and_kept() -> Result<()> {
    let file = json!({
        "version": 1,
        "next_id": 1007,
        "haptics": {"style": "light"},
        "custom": [
            {"id": 1000, "label": "m", "name": "Macro", "steps": ["ctrl+a", "x"]},
            {"id": 1001, "label": "h", "name": "h", "chord": "hyper+h"},
            {"id": 1002, "label": "far too long a label", "name": "l", "chord": "ctrl+l"},
            {"id": 1003, "label": "b", "name": "b", "chord": "ctrl+b", "text": "b"},
            {"id": 1004, "label": "⌃R", "name": "r", "chord": "ctrl+r", "icon": "clock"},
            {"id": 1005, "label": {"symbol": "clock"}, "name": "c", "chord": "ctrl+c"},
            {"id": 1006, "label": "ls", "name": "ls", "text": "ls", "enter": "shift"}
        ],
        "row": {
            "keys": ["ctrl", "trackpad", "custom:1000", "esc", {"key": "tab", "wide": true}, "more", "custom:1004"],
            "menu": ["arrows", "more", "paste", "custom:1002"],
            "height": 52
        },
        "compact": {"keys": ["arrows", "ctrl", "custom:01004", "custom:+1004", "custom:x", "", 7], "menu": []}
    });
    let mut rows = read(&file)?;
    assert_eq!(write(&rows)?, file);
    let row = Surface::Row;
    assert_eq!(rows.entries(row, Zone::Keys), [B(0), B(2), More, C(1004)]);
    assert_eq!(rows.entries(row, Zone::Menu), [B(16)]);
    assert_eq!(rows.entries(Surface::Compact, Zone::Keys), [B(0)]);
    assert_eq!(
        rows.custom_keys().map(|key| key.id()).collect::<Vec<_>>(),
        [1004]
    );
    assert!(!rows.available(Surface::Bar).contains(&C(1000)));
    assert_eq!(view(&rows, row, Mods::default()).items().count(), 4);
    assert!(
        press(&rows, 1000, Mods::default(), false)
            .effects
            .is_empty()
    );

    // Places count the keys that show; the hidden ones stay where they are.
    rows.apply(Edit::Move {
        surface: row,
        entry: C(1004),
        zone: Zone::Keys,
        index: 1,
    })?;
    assert_eq!(rows.entries(row, Zone::Keys), [B(0), C(1004), B(2), More]);
    rows.apply(Edit::UpdateCustom {
        id: 1004,
        draft: Draft {
            label: "⌃S".into(),
            name: "s".into(),
            sends: Sends::Chord("ctrl+s".into()),
        },
    })?;
    let written = write(&rows)?;
    assert_eq!(written["haptics"], file["haptics"]);
    assert_eq!(written["row"]["height"], 52);
    assert_eq!(
        written["custom"][4],
        json!({"id": 1004, "label": "⌃S", "name": "s", "chord": "ctrl+s", "icon": "clock"})
    );
    for index in [0, 1, 2, 3, 5, 6] {
        assert_eq!(written["custom"][index], file["custom"][index]);
    }
    let kept: Vec<_> = written["row"]["keys"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|token| {
            !["ctrl", "esc", "more", "custom:1004"]
                .iter()
                .any(|known| *token == known)
        })
        .cloned()
        .collect();
    assert_eq!(
        kept,
        [
            json!("trackpad"),
            json!("custom:1000"),
            json!({"key": "tab", "wide": true})
        ]
    );
    // An update of a key that this build cannot show would lose it.
    let hidden = Edit::UpdateCustom {
        id: 1000,
        draft: Draft {
            label: "x".into(),
            name: String::new(),
            sends: Sends::Chord("ctrl+x".into()),
        },
    };
    assert_eq!(rows.apply(hidden), Err(Error::Missing("the key")));
    Ok(())
}

/// A later build's field can have the name of a field that an update adds;
/// the update wins.
#[test]
fn an_update_replaces_an_old_field_of_the_same_name() -> Result<()> {
    let key = json!({"id": 1000, "label": "x", "name": "x", "chord": "ctrl+x", "enter": "later"});
    let mut rows = read(&json!({"version": 1, "custom": [key]}))?;
    assert_eq!(write(&rows)?["custom"][0], key);
    rows.apply(Edit::UpdateCustom {
        id: 1000,
        draft: Draft {
            label: "ls".into(),
            name: "list".into(),
            sends: Sends::Text {
                text: "ls".into(),
                enter: true,
            },
        },
    })?;
    assert_eq!(
        write(&rows)?["custom"][0],
        json!({"id": 1000, "label": "ls", "name": "list", "text": "ls", "enter": true})
    );
    Ok(())
}

/// Hidden entries take no room from the keys that show.
#[test]
fn hidden_entries_do_not_fill_the_row() -> Result<()> {
    let hidden: Vec<Value> = (0..15).map(|index| json!(format!("new-{index}"))).collect();
    let mut rows = read(&json!({"version": 1, "row": {"keys": hidden, "menu": []}}))?;
    let edit = |entry| Edit::Insert {
        surface: Surface::Row,
        entry,
        zone: Zone::Keys,
        index: 0,
    };
    for id in 0..15 {
        rows.apply(edit(B(id)))?;
    }
    assert_eq!(rows.apply(edit(B(15))), Err(Error::Full("the key row")));
    assert_eq!(decode(&encode(&rows)?)?, rows);
    Ok(())
}

/// Hidden entries have a bound of their own; at it, a new key is refused.
#[test]
fn a_list_full_of_hidden_entries_refuses_a_key() -> Result<()> {
    let hidden = vec!["new"; 128];
    let mut rows = read(&json!({"version": 1, "compact": {"keys": hidden}}))?;
    let edit = Edit::Insert {
        surface: Surface::Compact,
        entry: B(0),
        zone: Zone::Keys,
        index: 0,
    };
    assert_eq!(rows.apply(edit), Err(Error::Full("the compact row")));
    Ok(())
}

/// The app must leave a refused file as it is on disk, so each refusal is
/// an error and never a default.
#[test]
fn a_newer_version_is_refused_before_anything_else_is_read() {
    for file in [
        json!({"version": 2}),
        json!({"version": 2, "custom": "not a list", "row": 7}),
        json!({"version": u64::MAX}),
    ] {
        assert_eq!(read(&file), Err(Error::NewerVersion), "{file}");
    }
}

#[test]
fn a_damaged_file_is_refused() {
    let broken = Error::Invalid("the key bar file");
    for bytes in [
        &b""[..],
        b"{",
        b"[]",
        b"null",
        b"\"x\"",
        b"\xff\xfe",
        b"{\"version\":1}{",
    ] {
        assert_eq!(decode(bytes), Err(broken.clone()), "{bytes:?}");
    }
    let deep = format!("{{\"version\":1,\"x\":{}", "[".repeat(100_000));
    assert_eq!(decode(deep.as_bytes()), Err(broken));

    let key = |id: Value| json!({"id": id, "label": "x", "name": "x", "chord": "ctrl+x"});
    let version = Error::Invalid("the key bar file's version");
    let custom = Error::Invalid("the list of custom keys");
    let row = Error::Invalid("the key row");
    for (file, error) in [
        (json!({}), version.clone()),
        (json!({"version": 0}), version.clone()),
        (json!({"version": -1}), version.clone()),
        (json!({"version": "1"}), version.clone()),
        (json!({"version": 1.5}), version),
        (json!({"version": 1, "custom": {}}), custom.clone()),
        (json!({"version": 1, "custom": [7]}), custom.clone()),
        (
            json!({"version": 1, "custom": [{"label": "x"}]}),
            custom.clone(),
        ),
        (
            json!({"version": 1, "custom": [key(json!(999))]}),
            custom.clone(),
        ),
        (
            json!({"version": 1, "custom": [key(json!(u32::MAX))]}),
            custom.clone(),
        ),
        (
            json!({"version": 1, "custom": [key(json!(1e30))]}),
            custom.clone(),
        ),
        (
            json!({"version": 1, "custom": [key(json!(1000)), key(json!(1000))]}),
            custom,
        ),
        (
            json!({"version": 1, "next_id": "1000"}),
            Error::Invalid("the next custom key id"),
        ),
        (
            json!({"version": 1, "next_id": u32::MAX}),
            Error::Invalid("the next custom key id"),
        ),
        (json!({"version": 1, "row": []}), row.clone()),
        (json!({"version": 1, "row": {"keys": "ctrl"}}), row.clone()),
        (
            json!({"version": 1, "row": {"keys": ["ctrl", "ctrl"]}}),
            row.clone(),
        ),
        (
            json!({"version": 1, "row": {"keys": ["esc"], "menu": ["esc"]}}),
            row,
        ),
        (
            json!({"version": 1, "bar": {"menu": 1}}),
            Error::Invalid("the shortcuts bar"),
        ),
        (
            json!({"version": 1, "compact": 1}),
            Error::Invalid("the compact row"),
        ),
    ] {
        assert_eq!(read(&file), Err(error), "{file}");
    }
}

#[test]
fn a_file_over_a_limit_is_refused_and_not_cut() {
    let large = |what, limit| Err(Error::TooLarge { what, limit });
    let file = vec![b' '; 256 * 1024 + 1];
    assert_eq!(decode(&file), large("the key bar file", 256 * 1024));
    let mut file = b"{\"version\":1}".to_vec();
    file.resize(256 * 1024, b' ');
    assert_eq!(decode(&file), Ok(KeyRows::default()));

    // What fits on neither list is refused.
    let custom: Vec<_> = (1000..1041)
        .map(|id| json!({"id": id, "label": "x", "chord": "ctrl+x"}))
        .collect();
    let menu: Vec<_> = (1000..1041).map(|id| format!("custom:{id}")).collect();
    assert_eq!(
        read(&json!({"version": 1, "custom": custom, "row": {"menu": menu}})),
        large("the ⋯ menu", 40)
    );
    let unknown = vec!["new"; 129];
    assert_eq!(
        read(&json!({"version": 1, "bar": {"menu": unknown}})),
        large("the ⋯ menu", 128)
    );
    let custom: Vec<_> = (1000..1065)
        .map(|id| json!({"id": id, "label": "x", "chord": "ctrl+x"}))
        .collect();
    assert_eq!(
        read(&json!({"version": 1, "custom": custom})),
        large("the list of custom keys", 64)
    );
}

/// A build whose row holds more keys, or that knows keys which an older
/// build hid while it filled the row, can leave more than fit. The last ones
/// go to the menu: a refused file would take every key and snippet away.
#[test]
fn keys_that_do_not_fit_go_to_the_menu() -> Result<()> {
    let names = [
        "ctrl", "alt", "esc", "tab", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10",
        "f11", "new", "f12", "more",
    ];
    let file = json!({"version": 1, "row": {"keys": names, "menu": ["future", "paste"]}});
    let rows = read(&file)?;
    let on = rows.entries(Surface::Row, Zone::Keys);
    assert_eq!(on.len(), 15);
    // The menu's button cannot be in the menu, so it stays.
    assert_eq!(on.last(), Some(&More));
    assert_eq!(
        rows.entries(Surface::Row, Zone::Menu),
        [B(116), B(117), B(16)]
    );
    let written = write(&rows)?;
    assert_eq!(written["row"]["keys"][14], "new");
    assert_eq!(
        written["row"]["menu"],
        json!(["f11", "f12", "future", "paste"])
    );
    assert_eq!(decode(&encode(&rows)?)?, rows);

    let full = json!({"version": 1, "row": {"keys": names[..15]}});
    assert_eq!(write(&read(&full)?)?["row"]["keys"], full["row"]["keys"]);
    let bar = read(&json!({"version": 1, "bar": {"keys": names[..8]}}))?;
    assert_eq!(bar.entries(Surface::Bar, Zone::Keys).len(), 7);
    assert_eq!(bar.entries(Surface::Bar, Zone::Menu), [B(109)]);
    Ok(())
}

/// A key that is there twice is refused, also where it would not fit, and
/// thousands of copies take no time.
#[test]
fn a_repeated_key_that_does_not_fit_is_refused() {
    let repeated = Err(Error::Invalid("the shortcuts bar"));
    let names = ["ctrl", "alt", "esc", "tab", "f1", "f2", "f3", "f4", "f4"];
    assert_eq!(
        read(&json!({"version": 1, "bar": {"keys": names}})),
        repeated
    );
    assert_eq!(
        read(&json!({"version": 1, "bar": {"keys": names[..8], "menu": ["f4"]}})),
        repeated
    );
    let many = vec!["f1"; 40_000];
    let limit = Err(Error::TooLarge {
        what: "the shortcuts bar",
        limit: 128,
    });
    assert_eq!(read(&json!({"version": 1, "bar": {"keys": many}})), limit);
}

/// An id that the file has ever used, even only on a surface, never names a
/// new key.
#[test]
fn the_next_id_is_past_every_id_in_the_file() -> Result<()> {
    let add = |file: Value| -> Result<Applied> {
        read(&file)?.apply(Edit::AddCustom(Draft {
            label: "x".into(),
            name: String::new(),
            sends: Sends::Chord("ctrl+x".into()),
        }))
    };
    let key = json!({"id": 1007, "label": "x", "chord": "ctrl+x"});
    for (file, id) in [
        (json!({"version": 1, "custom": [key]}), 1008),
        (json!({"version": 1, "next_id": 3, "custom": [key]}), 1008),
        (
            json!({"version": 1, "next_id": 1100, "custom": [key]}),
            1100,
        ),
        (
            json!({"version": 1, "row": {"menu": ["custom:1200"]}}),
            1201,
        ),
        (json!({"version": 1, "row": {"menu": ["custom:12"]}}), 1000),
    ] {
        assert_eq!(add(file), Ok(Applied::Added(id)));
    }
    let last = json!({"version": 1, "row": {"menu": [format!("custom:{}", i32::MAX)]}});
    assert_eq!(add(last), Err(Error::Full("the list of custom key ids")));
    // The state after the last id was used can be read again.
    let used = json!({"version": 1, "next_id": 1_u32 << 31});
    assert_eq!(add(used), Err(Error::Full("the list of custom key ids")));
    Ok(())
}
