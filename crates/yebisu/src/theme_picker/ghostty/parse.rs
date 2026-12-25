//! The strict second parse of what the reader printed (reader.sh). The frame
//! must be exact; a colour this build does not know is skipped, as Ghostty
//! skips it. Later lines win.
use super::{Bold, Colours, Error};
use crate::theme::Theme;

/// The most the reader may answer, in bytes; the SSH client stops there too.
pub(crate) const MAX_REPLY: usize = 48 * 1024;
const MAX_VALUE: usize = 48;
const HEADER: &str = "ghostty-colours 1";
const TRAILER: &str = "end";

pub(crate) fn parse(reply: &[u8]) -> Result<Colours, Error> {
    if reply.len() > MAX_REPLY {
        return Err(Error::TooLarge);
    }
    let text = std::str::from_utf8(reply).map_err(|_| Error::Malformed)?;
    let body = text
        .strip_prefix(HEADER)
        .and_then(|rest| rest.strip_prefix('\n'))
        .and_then(|rest| rest.strip_suffix('\n'))
        .and_then(|rest| rest.strip_suffix(TRAILER))
        .filter(|rest| rest.is_empty() || rest.ends_with('\n'))
        .ok_or(Error::Malformed)?;
    let mut colours = Colours::default();
    let mut found = false;
    for line in body.lines() {
        let (key, value) = line.split_once(" = ").ok_or(Error::Malformed)?;
        if value.len() > MAX_VALUE || value.chars().any(char::is_control) {
            return Err(Error::Malformed);
        }
        found |= apply(&mut colours, key, value)?;
    }
    if found {
        Ok(colours)
    } else {
        Err(Error::Missing)
    }
}

/// Applies one line and says whether it set a colour. An empty value goes
/// back to Ghostty's default, as in Ghostty.
fn apply(colours: &mut Colours, key: &str, value: &str) -> Result<bool, Error> {
    let shade = colour(value);
    let default = Colours::default();
    match key {
        "background" | "foreground" => {
            let (slot, unset) = if key == "background" {
                (&mut colours.background, default.background)
            } else {
                (&mut colours.foreground, default.foreground)
            };
            if value.is_empty() {
                *slot = unset;
            } else if let Some(shade) = shade {
                *slot = shade;
            }
        }
        "cursor-color" | "selection-background" | "selection-foreground" => {
            let slot = match key {
                "cursor-color" => &mut colours.cursor,
                "selection-background" => &mut colours.selection_background,
                _ => &mut colours.selection_foreground,
            };
            if value.is_empty() || shade.is_some() {
                *slot = shade;
            }
        }
        "bold-color" => {
            if value == "bright" {
                colours.bold = Some(Bold::Bright);
                return Ok(true);
            }
            if value.is_empty() || shade.is_some() {
                colours.bold = shade.map(Bold::Colour);
            }
        }
        // The older spelling of `bold-color = bright`.
        "bold-is-bright" => match value {
            "true" => {
                colours.bold = Some(Bold::Bright);
                return Ok(true);
            }
            "false" | "" if colours.bold == Some(Bold::Bright) => colours.bold = None,
            _ => {}
        },
        "palette" => {
            if value.is_empty() {
                colours.palette = default.palette;
                return Ok(false);
            }
            let (index, shade) = value.split_once('=').ok_or(Error::Malformed)?;
            let entry = index_of(index.trim()).and_then(|index| colours.palette.get_mut(index));
            return Ok(match (entry, colour(shade.trim())) {
                (Some(entry), Some(shade)) => {
                    *entry = shade;
                    true
                }
                _ => false,
            });
        }
        _ => return Err(Error::Malformed),
    }
    Ok(shade.is_some())
}

/// A palette index as Ghostty reads one: decimal, or hexadecimal after `0x`.
fn index_of(text: &str) -> Option<usize> {
    let (digits, radix) = text.strip_prefix("0x").map_or((text, 10), |hex| (hex, 16));
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
        return None;
    }
    usize::from_str_radix(digits, radix)
        .ok()
        .filter(|index| *index < Theme::PALETTE)
}

/// `#rgb`, `#rrggbb`, either without its `#`, or one of the common X11 names.
fn colour(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => return Some(value),
            3 => {
                let digit = |shift: u32| ((value >> shift) & 0xf) * 0x11;
                return Some((digit(8) << 16) | (digit(4) << 8) | digit(0));
            }
            _ => {}
        }
    }
    let name = text.to_ascii_lowercase();
    NAMES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, value)| *value)
}

/// X11 names, with X11's values (its green, grey and purple are not CSS's).
const NAMES: &[(&str, u32)] = &[
    // keep-sorted start
    ("beige", 0xf5f5dc),
    ("black", 0x000000),
    ("blue", 0x0000ff),
    ("brown", 0xa52a2a),
    ("coral", 0xff7f50),
    ("cyan", 0x00ffff),
    ("gold", 0xffd700),
    ("gray", 0xbebebe),
    ("green", 0x00ff00),
    ("grey", 0xbebebe),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("magenta", 0xff00ff),
    ("maroon", 0xb03060),
    ("navy", 0x000080),
    ("orange", 0xffa500),
    ("orchid", 0xda70d6),
    ("pink", 0xffc0cb),
    ("purple", 0xa020f0),
    ("red", 0xff0000),
    ("salmon", 0xfa8072),
    ("tan", 0xd2b48c),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("white", 0xffffff),
    ("yellow", 0xffff00),
    // keep-sorted end
];
