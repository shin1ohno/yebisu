//! Names of the host's files as they may be shown, with a mark for what hides
//! (`letters`).
use crate::remote_scene::letters::{MARK, in_order, marked};

/// Characters of a path in one line.
const MAX_LINE: usize = 90;

/// The name with a mark for everything that hides or turns letters.
pub(in crate::remote_scene) fn shown(name: &str) -> String {
    let mut shown = marked(name);
    // Spaces at the end push nothing away that is there.
    if shown.ends_with(' ') {
        shown.pop();
        shown.push(MARK);
    }
    shown
}

/// What a host proposes as a name, without what cannot be in one. The person sees
/// and changes it before it is used.
pub(super) fn as_name(words: &str) -> String {
    let last = words.rsplit('/').next().unwrap_or_default();
    fitted(marked(last).replace(MARK, ""))
}

/// Shortened in its middle to what a file system takes. Other apps go by the
/// ending, so it keeps its own and gets no other one where it is cut.
fn fitted(name: String) -> String {
    const MOST: usize = 240;
    const CUT: &str = "…";
    if name.len() <= MOST {
        return name;
    }
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    let ending = ending.filter(|ending| ending.len() <= 12);
    let ending = ending.map_or_else(|| CUT.to_owned(), |ending| format!("{CUT}.{ending}"));
    let mut room = MOST - ending.len();
    let fits = |letter: &char| {
        let left = room.checked_sub(letter.len_utf8());
        room = left.unwrap_or(0);
        left.is_some()
    };
    let start: String = name.chars().take_while(fits).collect();
    start + &ending
}

/// The name for the screen: also one that has words from right to left is read
/// from its first letter to its ending.
pub(in crate::remote_scene) fn read(name: &str) -> String {
    in_order(&shown(name))
}

/// A path for one line: the end says where it is.
pub(in crate::remote_scene) fn short_path(path: &str) -> String {
    let shown = shown(path);
    let count = shown.chars().count();
    if count <= MAX_LINE {
        return in_order(&shown);
    }
    let tail: String = shown.chars().skip(count - MAX_LINE + 1).collect();
    in_order(&format!("…{tail}"))
}

/// The last name of a path.
pub(in crate::remote_scene) fn last(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path)
}

/// A name for a copy of this file on the iPad: the one that the person saw, its
/// marks with it. Without them it could become a file of another type.
pub(in crate::remote_scene) fn file_name(path: &str) -> String {
    let name = fitted(shown(last(path)));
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
