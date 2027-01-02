//! A theme someone else wrote: role colours, the terminal's selection and any
//! of the 256 terminal colours, read from a desktop theme's JSON.
//!
//! The bytes are untrusted: they are bounded, every colour is `#rrggbb`, and a
//! wrong one is refused by its key. Keys this app does not use are ignored; a
//! colour that is not given keeps the owner default's.
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The largest theme read, from the clipboard or from this app's own file.
pub(crate) const LIMIT: usize = 64 * 1024;
const NAME_LIMIT: usize = 64;
const UNNAMED: &str = "Imported theme";

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error("the theme is larger than 64 KB")]
    TooLarge,
    #[error("the text is not a JSON object")]
    NotJson,
    #[error("\"{0}\" is not a colour like #2e3440")]
    Color(String),
    #[error("\"ansi\" is not a list of 16 colours")]
    Ansi,
    #[error("\"palette\" is not a map of colour numbers")]
    Palette,
    #[error("\"palette\" has \"{0}\", which is not a number from 0 to 255")]
    Index(String),
    #[error("the theme has no colours this app knows")]
    NoColors,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Roles {
    pub(crate) background: Option<u32>,
    pub(crate) foreground: Option<u32>,
    pub(crate) cursor: Option<u32>,
    pub(crate) bold: Option<u32>,
    pub(crate) muted: Option<u32>,
    pub(crate) primary: Option<u32>,
    /// Selected terminal text; without it the primary colour marks it.
    pub(crate) selection: Option<u32>,
}

type Slot = fn(&mut Roles) -> &mut Option<u32>;

const ROLES: [(&str, Slot); 7] = [
    ("background", |roles| &mut roles.background),
    ("foreground", |roles| &mut roles.foreground),
    ("cursor", |roles| &mut roles.cursor),
    ("bold", |roles| &mut roles.bold),
    ("muted", |roles| &mut roles.muted),
    ("primary", |roles| &mut roles.primary),
    ("selection", |roles| &mut roles.selection),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CustomTheme {
    /// Shown as is: no control or direction characters, never empty.
    pub(crate) name: String,
    pub(crate) roles: Roles,
    /// Terminal colours by number; the others stay stock.
    pub(crate) palette: BTreeMap<u8, u32>,
}

fn color(key: &str, value: &Value) -> Result<u32, Error> {
    value
        .as_str()
        .and_then(|text| text.strip_prefix('#'))
        // `from_str_radix` would also take a sign.
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .ok_or_else(|| Error::Color(key.to_owned()))
}

/// `text` for a message or a row, whatever it holds.
fn shown(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl CustomTheme {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > LIMIT {
            return Err(Error::TooLarge);
        }
        let document: Map<String, Value> =
            serde_json::from_slice(bytes).map_err(|_| Error::NotJson)?;
        let mut roles = Roles::default();
        for (key, slot) in ROLES {
            if let Some(value) = document.get(key) {
                *slot(&mut roles) = Some(color(key, value)?);
            }
        }
        let mut palette = BTreeMap::new();
        if let Some(ansi) = document.get("ansi") {
            let ansi = ansi.as_array().filter(|list| list.len() == 16);
            for (index, value) in (0u8..).zip(ansi.ok_or(Error::Ansi)?) {
                palette.insert(index, color(&format!("ansi[{index}]"), value)?);
            }
        }
        if let Some(colors) = document.get("palette") {
            for (key, value) in colors.as_object().ok_or(Error::Palette)? {
                let index = key
                    .parse::<u8>()
                    .ok()
                    .filter(|index| index.to_string() == *key)
                    .ok_or_else(|| Error::Index(shown(key, 16)))?;
                palette.insert(index, color(&format!("palette.{index}"), value)?);
            }
        }
        if roles == Roles::default() && palette.is_empty() {
            return Err(Error::NoColors);
        }
        let name = document.get("name").and_then(Value::as_str);
        let name = name
            .map(|name| shown(name, NAME_LIMIT))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| UNNAMED.to_owned());
        Ok(Self {
            name,
            roles,
            palette,
        })
    }

    /// What `parse` reads back as the same theme.
    pub(crate) fn to_json(&self) -> Value {
        let hex = |color: u32| Value::from(format!("#{color:06x}"));
        let mut document = Map::new();
        document.insert("name".into(), self.name.clone().into());
        let mut roles = self.roles.clone();
        for (key, slot) in ROLES {
            if let Some(color) = *slot(&mut roles) {
                document.insert(key.into(), hex(color));
            }
        }
        let palette: Map<_, _> = self
            .palette
            .iter()
            .map(|(index, color)| (index.to_string(), hex(*color)))
            .collect();
        document.insert("palette".into(), json!(palette));
        Value::Object(document)
    }
}

#[cfg(test)]
#[path = "custom_tests.rs"]
mod tests;
