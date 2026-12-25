//! The palette in the settings file, under a key of its own: an older build
//! ignores it and keeps its built-in theme. A missing, unknown or damaged
//! value means "no palette" and never fails the file.
use super::{Bold, Colours, HostTheme, Imported, MAX_HOST};
use crate::theme::Theme;
use serde_json::{Map, Value, json};
use std::sync::Arc;

const KEY: &str = "ghostty_theme";
const ANSI: usize = 16;

pub(crate) fn read_local(document: &Value) -> HostTheme {
    document.get(KEY).and_then(decode).unwrap_or_default()
}

/// Without a palette the stored value stays as it is, so data this build
/// cannot read is not erased.
pub(crate) fn patch_local(document: &mut Map<String, Value>, chosen: &HostTheme) {
    if let Some(imported) = &chosen.palette {
        document.insert(KEY.to_owned(), encode(imported, chosen.selected));
    }
}

fn hex(colour: u32) -> String {
    format!("{colour:06x}")
}

fn encode(imported: &Imported, selected: bool) -> Value {
    let colours = &imported.colours;
    // The 240 entries a theme rarely touches are written only when changed.
    let kept = if colours.palette[ANSI..] == Theme::default().palette[ANSI..] {
        ANSI
    } else {
        Theme::PALETTE
    };
    let palette: String = colours.palette[..kept].iter().copied().map(hex).collect();
    json!({
        "selected": selected,
        "host": imported.host,
        "background": hex(colours.background),
        "foreground": hex(colours.foreground),
        "cursor": colours.cursor.map(hex),
        "bold": colours.bold.map(|bold| match bold {
            Bold::Bright => "bright".to_owned(),
            Bold::Colour(colour) => hex(colour),
        }),
        "selection_background": colours.selection_background.map(hex),
        "selection_foreground": colours.selection_foreground.map(hex),
        "palette": palette,
    })
}

fn colour(text: &str) -> Option<u32> {
    (text.len() == 6 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(text, 16).ok())
        .flatten()
}

fn decode(value: &Value) -> Option<HostTheme> {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    // Absent and null mean "not set"; anything else must be a colour.
    let optional = |key: &str| match value.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(stored) => stored.as_str().and_then(colour).map(Some),
    };
    let host = text("host")?;
    if host.is_empty() || host.chars().count() > MAX_HOST || host.chars().any(char::is_control) {
        return None;
    }
    let mut palette = Theme::default().palette;
    let stored = text("palette")?;
    if ![ANSI * 6, Theme::PALETTE * 6].contains(&stored.len()) {
        return None;
    }
    for (entry, digits) in palette.iter_mut().zip(stored.as_bytes().as_chunks::<6>().0) {
        *entry = std::str::from_utf8(digits).ok().and_then(colour)?;
    }
    let colours = Colours {
        background: text("background").and_then(colour)?,
        foreground: text("foreground").and_then(colour)?,
        cursor: optional("cursor")?,
        bold: if text("bold") == Some("bright") {
            Some(Bold::Bright)
        } else {
            optional("bold")?.map(Bold::Colour)
        },
        selection_background: optional("selection_background")?,
        selection_foreground: optional("selection_foreground")?,
        palette,
    };
    Some(HostTheme {
        selected: value.get("selected")?.as_bool()?,
        palette: Some(Arc::new(Imported::new(host, colours))),
    })
}
