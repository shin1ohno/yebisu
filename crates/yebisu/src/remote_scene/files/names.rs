//! Names of the host's files as they may be shown. A name can hold letters that
//! nobody sees, or that turn the ones around them: `gnp.exe` can look like
//! `exe.png`. Each of them is shown as a mark in its place.
use crate::remote_scene::notice::{is_unseen, reorders};

const MARK: char = '\u{fffd}';
/// Characters of a path in one line.
const MAX_LINE: usize = 90;

fn is_hidden(c: char) -> bool {
    let is_odd_space = c.is_whitespace() && c != ' ' && c != '\u{3000}';
    // Variation selectors and tags are seen nowhere.
    let is_selector = matches!(c, '\u{fe00}'..='\u{fe0e}' | '\u{e0000}'..='\u{e0fff}' | '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' | '\u{180b}'..='\u{180f}' | '\u{2065}'..='\u{206f}' | '\u{fff0}'..='\u{fffb}');
    c.is_control() || reorders(c) || is_unseen(c) || is_odd_space || is_selector
}

/// A letter of a text, or the mark for one that hides or turns others.
pub(in crate::remote_scene) fn shown_letter(letter: char) -> char {
    if is_hidden(letter) { MARK } else { letter }
}

/// The name with a mark for everything that hides or turns letters.
pub(in crate::remote_scene) fn shown(name: &str) -> String {
    let mut before = ' ';
    let marked = |c: char| {
        // It asks for the colours of a sign, and means nothing after a letter.
        let is_idle = c == '\u{fe0f}' && before.is_alphanumeric();
        before = c;
        if is_hidden(c) || is_idle { MARK } else { c }
    };
    let mut shown: String = name.chars().map(marked).collect();
    // Spaces at the end push nothing away that is there.
    if shown.ends_with(' ') {
        shown.pop();
        shown.push(MARK);
    }
    shown
}

/// What a host proposes as a name, without what cannot be in one.
pub(super) fn as_name(words: &str) -> String {
    let last = words.rsplit('/').next().unwrap_or_default();
    fitted(last.chars().filter(|c| !is_hidden(*c)).collect())
}

/// Shortened before its ending to what a file system takes.
fn fitted(name: String) -> String {
    const MOST: usize = 240;
    if name.len() <= MOST {
        return name;
    }
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    let ending = ending.filter(|ending| ending.len() <= 12);
    let ending = ending.map_or_else(String::new, |ending| format!(".{ending}"));
    let mut room = MOST - ending.len();
    let fits = |letter: &char| {
        let left = room.checked_sub(letter.len_utf8());
        room = left.unwrap_or(0);
        left.is_some()
    };
    let start: String = name.chars().take_while(fits).collect();
    start + &ending
}

/// A path for one line: the end says where it is.
pub(in crate::remote_scene) fn short_path(path: &str) -> String {
    let shown = shown(path);
    let count = shown.chars().count();
    if count <= MAX_LINE {
        return shown;
    }
    let tail: String = shown.chars().skip(count - MAX_LINE + 1).collect();
    format!("…{tail}")
}

/// The last name of a path.
pub(in crate::remote_scene) fn last(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path)
}

/// A name for a copy of this file on the iPad.
pub(in crate::remote_scene) fn file_name(path: &str) -> String {
    let name = as_name(last(path));
    let is_name = !name.is_empty() && name.chars().any(|c| c != '.');
    if is_name { name } else { "file".to_owned() }
}

/// The folder to show for a place that the host named, and what is marked in it.
pub(in crate::remote_scene) fn folder_of(path: &str, reveal: bool) -> (String, Option<String>) {
    let path = path.trim_end_matches('/');
    let whole = |path: &str| {
        if path.is_empty() {
            "/".to_owned()
        } else {
            path.to_owned()
        }
    };
    match path.rsplit_once('/') {
        Some((folder, name)) if reveal => (whole(folder), Some(name.to_owned())),
        _ => (whole(path), None),
    }
}

/// A size as the Files app says it.
pub(in crate::remote_scene) fn size(bytes: u64) -> String {
    const STEPS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1_000 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1_000.0;
    let mut steps = STEPS.iter();
    let mut unit = steps.next().unwrap_or(&"KB");
    while value >= 999.5
        && let Some(next) = steps.next()
    {
        value /= 1_000.0;
        unit = next;
    }
    if value < 9.95 {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
