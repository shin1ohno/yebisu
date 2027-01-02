//! The key bar's file, `yebisu-key-rows.json`.
//!
//! A refused file must stay as it is on disk; only an explicit Reset may
//! replace it. The app does the reading and writing.

use super::{
    catalog,
    config::{
        CUSTOM_END, CUSTOM_FIRST, CUSTOM_LIST, Entry, Extra, KeyRows, OFFERED, Stored, Surface,
        SurfaceRows, Zone,
    },
    custom::{CustomAction, CustomKey, Draft, Sends, is_custom_id},
};
use crate::{Error, Result};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// The version that this build reads and writes.
const VERSION: u64 = 1;
/// What an error calls the file.
const FILE: &str = "the key bar file";
const FILE_BYTES: usize = 256 * 1024;
/// What a custom key's name in a surface's list starts with.
const CUSTOM: &str = "custom:";

/// Reads the file. A missing file is `KeyRows::default()`, not an empty one.
pub fn decode(bytes: &[u8]) -> Result<KeyRows> {
    if bytes.len() > FILE_BYTES {
        return Err(too_large());
    }
    let Ok(Value::Object(fields)) = serde_json::from_slice(bytes) else {
        return Err(Error::Invalid(FILE));
    };
    match fields.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(version) if version > VERSION => return Err(Error::NewerVersion),
        _ => return Err(Error::Invalid("the key bar file's version")),
    }
    let mut rows = KeyRows::default();
    let (mut custom, mut next_id) = (None, None);
    let mut surfaces = [None, None, None];
    for (name, value) in fields {
        match name.as_str() {
            "version" => {}
            "custom" => custom = Some(value),
            "next_id" => next_id = Some(value),
            "compact" => surfaces[0] = Some(value),
            "row" => surfaces[1] = Some(value),
            "bar" => surfaces[2] = Some(value),
            _ => {
                rows.extra.0.insert(name, value);
            }
        }
    }
    rows.custom = custom.map_or(Ok(Vec::new()), read_custom)?;
    for (surface, value) in Surface::ALL.into_iter().zip(surfaces) {
        *rows.stored_mut(surface) = match value {
            None | Some(Value::Null) => None,
            Some(value) => Some(read_surface(surface, value)?),
        };
    }
    rows.next_id = read_next_id(&rows, next_id)?;
    rows.check_lists()?;
    for surface in Surface::ALL {
        rows.move_surplus_to_menu(surface);
    }
    rows.forget_defaults();
    rows.check()?;
    Ok(rows)
}

/// Writes the file's bytes, with what a later build put in it.
pub fn encode(rows: &KeyRows) -> Result<Vec<u8>> {
    let mut fields = Map::new();
    fields.insert("version".into(), VERSION.into());
    fields.insert("next_id".into(), rows.next_id.into());
    let custom = rows.custom.iter().map(write_custom).collect();
    fields.insert("custom".into(), Value::Array(custom));
    for (surface, name) in Surface::ALL.into_iter().zip(["compact", "row", "bar"]) {
        if let Some(surface) = rows.stored(surface) {
            fields.insert(name.into(), write_surface(surface));
        }
    }
    let file = with_extra(fields, &rows.extra);
    let bytes = serde_json::to_vec(&file).map_err(|_| Error::Invalid(FILE))?;
    if bytes.len() > FILE_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

fn too_large() -> Error {
    Error::TooLarge {
        what: FILE,
        limit: FILE_BYTES,
    }
}

/// `fields` and those of a later build, which never replace this build's.
fn with_extra(mut fields: Map<String, Value>, extra: &Extra) -> Value {
    for (name, value) in &extra.0 {
        fields.entry(name).or_insert_with(|| value.clone());
    }
    Value::Object(fields)
}

fn read_custom(value: Value) -> Result<Vec<CustomKey>> {
    let invalid = Error::Invalid(CUSTOM_LIST);
    let Value::Array(values) = value else {
        return Err(invalid);
    };
    let mut ids = BTreeSet::new();
    values
        .into_iter()
        .map(|value| {
            let id = value
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|id| u32::try_from(id).ok())
                .filter(|&id| is_custom_id(id) && ids.insert(id))
                .ok_or(invalid.clone())?;
            Ok(usable(id, &value).unwrap_or_else(|| CustomKey::hidden(id, value)))
        })
        .collect()
}

/// The key in `value`, if this build can show and press it.
fn usable(id: u32, value: &Value) -> Option<CustomKey> {
    let fields = value.as_object()?;
    let text = |name: &str| match fields.get(name) {
        None => Some(""),
        Some(value) => value.as_str(),
    };
    let (sends, known) = match (fields.get("chord"), fields.get("text")) {
        (Some(chord), None) => (Sends::Chord(chord.as_str()?.to_owned()), "chord"),
        (None, Some(body)) => {
            let enter = fields.get("enter").map_or(Some(false), Value::as_bool)?;
            let text = body.as_str()?.to_owned();
            (Sends::Text { text, enter }, "text")
        }
        _ => return None,
    };
    let is_text = known == "text";
    let extra = fields
        .iter()
        .filter(|(name, _)| {
            let name = name.as_str();
            !["id", "label", "name", known].contains(&name) && !(is_text && name == "enter")
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let draft = Draft {
        label: text("label")?.to_owned(),
        name: text("name")?.to_owned(),
        sends,
    };
    CustomKey::new(id, &draft, Extra(extra)).ok()
}

fn write_custom(key: &CustomKey) -> Value {
    let mut fields = Map::new();
    fields.insert("id".into(), key.id().into());
    fields.insert("label".into(), key.label().into());
    fields.insert("name".into(), key.name().into());
    match key.action() {
        CustomAction::Chord(chord) => {
            fields.insert("chord".into(), chord.canonical().into());
        }
        CustomAction::Text { text, enter } => {
            fields.insert("text".into(), text.as_str().into());
            fields.insert("enter".into(), (*enter).into());
        }
        CustomAction::Unknown(hidden) => return hidden.0.clone(),
    }
    with_extra(fields, &key.extra)
}

fn read_surface(surface: Surface, value: Value) -> Result<SurfaceRows> {
    let invalid = Error::Invalid(surface.title());
    let Value::Object(fields) = value else {
        return Err(invalid);
    };
    let mut rows = SurfaceRows::default();
    for (name, value) in fields {
        let zone = match name.as_str() {
            "keys" => Zone::Keys,
            "menu" => Zone::Menu,
            "offered" => {
                rows.offered = Some(read_offered(surface, value)?);
                continue;
            }
            _ => {
                rows.extra.0.insert(name, value);
                continue;
            }
        };
        let Value::Array(entries) = value else {
            return Err(invalid);
        };
        *rows.list_mut(zone) = entries
            .into_iter()
            .map(|value| match value.as_str().and_then(entry) {
                Some(entry) if entry.fits(surface, zone) => Stored::Known(entry),
                _ => Stored::Kept(value),
            })
            .collect();
    }
    Ok(rows)
}

fn read_offered(surface: Surface, value: Value) -> Result<Vec<String>> {
    let invalid = Error::Invalid(surface.title());
    let Value::Array(names) = value else {
        return Err(invalid);
    };
    if names.len() > OFFERED {
        return Err(Error::TooLarge {
            what: surface.title(),
            limit: OFFERED,
        });
    }
    names
        .into_iter()
        .map(|name| match name {
            Value::String(name) => Ok(name),
            _ => Err(invalid.clone()),
        })
        .collect()
}

fn write_surface(rows: &SurfaceRows) -> Value {
    let list = |zone| -> Value {
        rows.list(zone)
            .iter()
            .map(|stored| match stored {
                Stored::Known(entry) => Value::from(name(*entry)),
                Stored::Kept(value) => value.clone(),
            })
            .collect()
    };
    let mut fields = Map::new();
    fields.insert("keys".into(), list(Zone::Keys));
    fields.insert("menu".into(), list(Zone::Menu));
    if let Some(offered) = &rows.offered {
        fields.insert("offered".into(), offered.clone().into());
    }
    with_extra(fields, &rows.extra)
}

/// The entry with `name`, only in the spelling that `name` writes.
fn entry(name: &str) -> Option<Entry> {
    if let Some(digits) = name.strip_prefix(CUSTOM) {
        let id: u32 = digits.parse().ok()?;
        return (is_custom_id(id) && id.to_string() == digits).then_some(Entry::Custom(id));
    }
    match name {
        catalog::ARROWS_NAME => Some(Entry::Arrows),
        catalog::MORE_NAME => Some(Entry::More),
        _ => catalog::id_of(name).map(Entry::Builtin),
    }
}

fn name(entry: Entry) -> String {
    match entry {
        Entry::Custom(id) => format!("{CUSTOM}{id}"),
        Entry::Arrows => catalog::ARROWS_NAME.to_owned(),
        Entry::More => catalog::MORE_NAME.to_owned(),
        Entry::Builtin(id) => catalog::by_id(id)
            .map(|key| key.name.to_owned())
            .unwrap_or_default(),
    }
}

/// The file's next id, but past every id that the file has.
fn read_next_id(rows: &KeyRows, value: Option<Value>) -> Result<u32> {
    let stored = match value {
        None => CUSTOM_FIRST,
        Some(value) => value
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
            .filter(|&id| id <= CUSTOM_END)
            .ok_or(Error::Invalid("the next custom key id"))?,
    };
    let placed = Surface::ALL
        .into_iter()
        .filter_map(|surface| rows.stored(surface))
        .flat_map(SurfaceRows::known)
        .filter_map(|entry| match entry {
            Entry::Custom(id) => Some(id),
            _ => None,
        });
    let used = rows.custom.iter().map(CustomKey::id).chain(placed).max();
    // Every custom id is below CUSTOM_END, so this cannot overflow.
    Ok(stored
        .max(CUSTOM_FIRST)
        .max(used.map_or(CUSTOM_FIRST, |id| id + 1)))
}
