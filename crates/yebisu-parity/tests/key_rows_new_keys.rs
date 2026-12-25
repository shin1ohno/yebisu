//! Issue 889: a changed surface is a copy of the keys, so it does not follow
//! a later default. The copy remembers which keys there were, and the page can
//! say which ones came since.
use serde_json::{Value, json};
use yebisu_parity::{
    Error, Result,
    key_rows::{
        Applied, Edit, Entry, KeyRows, Surface, Zone,
        catalog::{by_id, id_of, ids},
        decode, encode,
    },
};

const ROW: Surface = Surface::Row;

fn read(value: &Value) -> Result<KeyRows> {
    decode(value.to_string().as_bytes())
}

fn write(rows: &KeyRows) -> Result<Value> {
    serde_json::from_slice(&encode(rows)?).map_err(|_| Error::Invalid("the written file"))
}

fn key(name: &str) -> Entry {
    Entry::Builtin(id_of(name).unwrap_or_else(|| panic!("no key {name}")))
}

/// The names of every built-in key but `later`'s.
fn all_but(later: &[&str]) -> Vec<&'static str> {
    ids()
        .filter_map(|id| by_id(id).map(|key| key.name))
        .filter(|name| !later.contains(name))
        .collect()
}

/// The row of a build without Page Up and Page Down, with esc moved to the
/// front.
fn old_file() -> Value {
    json!({
        "version": 1,
        "row": {
            "keys": ["esc", "ctrl", "tab", "arrows", "more", "hide"],
            "menu": ["paste"],
            "offered": all_but(&["page-up", "page-down"])
        }
    })
}

fn insert(entry: Entry) -> Edit {
    Edit::Insert {
        surface: ROW,
        entry,
        zone: Zone::Keys,
        index: 1,
    }
}

#[test]
fn issue_889_a_changed_row_names_the_keys_that_came_since() -> Result<()> {
    let mut rows = read(&old_file())?;
    assert_eq!(rows.new_keys(ROW), [key("page-up"), key("page-down")]);
    let order = rows.entries(ROW, Zone::Keys);
    assert_eq!(order[..2], [key("esc"), key("ctrl")]);
    // Nothing is told about a surface that follows the default.
    assert!(rows.new_keys(Surface::Bar).is_empty());
    // It is told until a person answers, also after another change.
    rows.apply(Edit::Remove {
        surface: ROW,
        entry: key("tab"),
    })?;
    assert_eq!(rows.new_keys(ROW).len(), 2);
    let again = decode(&encode(&rows)?)?;
    assert_eq!(again.new_keys(ROW).len(), 2);

    let mut seen = read(&old_file())?;
    assert_eq!(seen.apply(Edit::SeenNewKeys(ROW))?, Applied::Changed);
    assert!(seen.new_keys(ROW).is_empty());
    assert_eq!(seen.entries(ROW, Zone::Keys), order);
    assert!(decode(&encode(&seen)?)?.new_keys(ROW).is_empty());
    assert_eq!(seen.apply(Edit::SeenNewKeys(ROW))?, Applied::Nothing);
    Ok(())
}

#[test]
fn issue_889_a_key_that_was_added_is_not_new_again() -> Result<()> {
    let mut rows = read(&old_file())?;
    rows.apply(insert(key("page-up")))?;
    assert_eq!(rows.new_keys(ROW), [key("page-down")]);
    rows.apply(Edit::Remove {
        surface: ROW,
        entry: key("page-up"),
    })?;
    rows.apply(insert(key("page-down")))?;
    assert!(rows.new_keys(ROW).is_empty());
    assert!(decode(&encode(&rows)?)?.new_keys(ROW).is_empty());
    Ok(())
}

/// The file can have a key that its list does not name, from another build or
/// by hand. A person who has the key needs no news of it.
#[test]
fn issue_889_a_key_on_the_row_is_not_new() -> Result<()> {
    let mut file = old_file();
    file["row"]["menu"] = json!(["page-up"]);
    assert_eq!(read(&file)?.new_keys(ROW), [key("page-down")]);
    Ok(())
}

/// A surface that is changed now has seen every key of this build.
#[test]
fn issue_889_a_change_now_remembers_todays_keys() -> Result<()> {
    let mut rows = KeyRows::default();
    let first = Edit::Remove {
        surface: ROW,
        entry: key("esc"),
    };
    rows.apply(first.clone())?;
    assert!(rows.new_keys(ROW).is_empty());
    assert_eq!(write(&rows)?["row"]["offered"], json!(all_but(&[])));

    // A file without the list says nothing about what was there, so nothing
    // is called new; the next change starts the list.
    let mut file = old_file();
    file["row"]
        .as_object_mut()
        .and_then(|row| row.remove("offered"));
    let mut rows = read(&file)?;
    assert!(rows.new_keys(ROW).is_empty());
    assert_eq!(write(&rows)?["row"], file["row"]);
    rows.apply(first)?;
    assert_eq!(write(&rows)?["row"]["offered"], json!(all_but(&[])));

    // Today's keys put back are the default, whatever the list says.
    let mut rows = KeyRows::default();
    for index in [1, 0] {
        rows.apply(Edit::Move {
            surface: ROW,
            entry: key("ctrl"),
            zone: Zone::Keys,
            index,
        })?;
    }
    assert!(rows.is_default(ROW));
    assert_eq!(rows, KeyRows::default());
    Ok(())
}

/// A later build's names stay in the list, so that build does not offer its
/// keys once more after this one wrote the file.
#[test]
fn issue_889_a_later_builds_keys_stay_in_the_list() -> Result<()> {
    let mut file = old_file();
    file["row"]["offered"] = json!(["ctrl", "trackpad"]);
    let mut rows = read(&file)?;
    assert_eq!(write(&rows)?["row"]["offered"], json!(["ctrl", "trackpad"]));
    rows.apply(Edit::SeenNewKeys(ROW))?;
    let offered = &write(&rows)?["row"]["offered"];
    let names: Vec<&str> = offered
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    assert!(names.contains(&"trackpad") && names.contains(&"page-up"));
    assert_eq!(names.iter().filter(|name| **name == "ctrl").count(), 1);

    for damaged in [json!("ctrl"), json!([7]), json!({"ctrl": true})] {
        file["row"]["offered"] = damaged;
        assert_eq!(read(&file), Err(Error::Invalid("the key row")));
    }
    // A full list takes no more names, or this build would refuse its own file.
    file["row"]["offered"] = json!(vec!["x"; 1024]);
    let mut full = read(&file)?;
    full.apply(Edit::SeenNewKeys(ROW))?;
    full.apply(insert(key("page-up")))?;
    assert_eq!(decode(&encode(&full)?)?, full);
    file["row"]["offered"] = json!(vec!["x"; 1025]);
    assert_eq!(
        read(&file),
        Err(Error::TooLarge {
            what: "the key row",
            limit: 1024
        })
    );
    Ok(())
}
