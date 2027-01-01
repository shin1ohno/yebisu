//! A person's own key row, from a file that another build wrote.
use serde_json::json;
use yebisu_parity::{
    Error, Result,
    key_rows::{
        Entry, KeyRows, Surface, Zone,
        catalog::{by_id, id_of, ids},
        decode, encode,
    },
};

const ROW: Surface = Surface::Row;

fn key(name: &str) -> Entry {
    match name {
        "arrows" => Entry::Arrows,
        "more" => Entry::More,
        _ => Entry::Builtin(id_of(name).unwrap_or_else(|| panic!("no key {name}"))),
    }
}

fn keys(names: &[&str]) -> Vec<Entry> {
    names.iter().copied().map(key).collect()
}

/// The row has the saved keys in the saved order; a name that this build does
/// not know is left out. The editor offers every other key. A file with a key
/// twice is damaged and refused whole (`a_damaged_file_is_refused`).
#[test]
fn review_1282194412_a_saved_row_is_in_the_persons_order() -> Result<()> {
    let saved = ["esc", "page-up", "ctrl", "bogus", "more", "hide"];
    let file = json!({"version": 1, "row": {"keys": saved}});
    let rows = decode(file.to_string().as_bytes())?;
    let order = keys(&["esc", "page-up", "ctrl", "more", "hide"]);
    assert_eq!(rows.entries(ROW, Zone::Keys), order);
    let menu = rows.entries(ROW, Zone::Menu);
    let offered = rows.available(ROW);
    for id in ids() {
        let entry = Entry::Builtin(id);
        let places = [&order, &menu, &offered].map(|list| list.contains(&entry));
        let name = by_id(id).map(|key| key.name);
        assert_eq!(places.iter().filter(|there| **there).count(), 1, "{name:?}");
    }
    // A file without a row has the row of this build.
    let empty = decode(br#"{"version":1}"#)?;
    assert_eq!(
        empty.entries(ROW, Zone::Keys),
        KeyRows::default().entries(ROW, Zone::Keys)
    );
    Ok(())
}

/// An update never moves a person's keys: not for another default order, not
/// for a new key, and not for a key that is gone.
#[test]
fn review_14890694349_an_update_keeps_the_persons_row() -> Result<()> {
    let old: Vec<&str> = ids()
        .filter_map(|id| by_id(id).map(|key| key.name))
        .filter(|name| *name != "page-up")
        .collect();
    let saved = ["esc", "ctrl", "gone", "up", "down", "paste"];
    let file = json!({"version": 1, "row": {"keys": saved, "menu": [], "offered": old}});
    let rows = decode(file.to_string().as_bytes())?;
    let order = keys(&["esc", "ctrl", "up", "down", "paste"]);
    assert_ne!(order, KeyRows::default().entries(ROW, Zone::Keys));
    assert_eq!(rows.entries(ROW, Zone::Keys), order);
    assert!(rows.entries(ROW, Zone::Menu).is_empty());
    // The new key is only told about, in the editor.
    assert_eq!(rows.new_keys(ROW), keys(&["page-up"]));
    assert!(rows.available(ROW).contains(&key("page-up")));
    // The key that is gone comes back with the build that has it.
    let written: serde_json::Value =
        serde_json::from_slice(&encode(&rows)?).map_err(|_| Error::Invalid("the written file"))?;
    assert_eq!(written["row"]["keys"], json!(saved));
    Ok(())
}
