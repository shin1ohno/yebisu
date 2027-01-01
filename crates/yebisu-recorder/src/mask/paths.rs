//! Paths, and what in them is a secret. A folder can have a name like a token: then
//! that name is the value, and the folders around it are those of everything else.
//! Base64 has slashes too, but hardly ever words between them.

use super::shape::{MIN_LONE, in_words, is_lone_secret, is_random, wordy};
use std::ops::Range;

/// Folders at the root of a disk. Random letters do not begin with one of them.
const ROOTS: &[&str] = &[
    // keep-sorted start
    "Applications",
    "Library",
    "System",
    "Users",
    "Volumes",
    "app",
    "bin",
    "boot",
    "data",
    "dev",
    "etc",
    "home",
    "lib",
    "lib64",
    "media",
    "mnt",
    "nix",
    "opt",
    "private",
    "proc",
    "root",
    "run",
    "sbin",
    "srv",
    "sys",
    "tmp",
    "usr",
    "var",
    "work",
    "workspace",
    "workspaces",
    // keep-sorted end
];

/// Letters in the words of a path that does not begin at a root, at least.
const MIN_WORDS: usize = 8;

/// Where in `line` a path begins that starts at a root or at somebody's home.
pub(super) fn start(line: &str) -> Option<usize> {
    let is_free = |at: usize| {
        let before = line[..at].chars().next_back();
        before.is_none_or(|before| before.is_whitespace() || ":;=,'\"(".contains(before))
    };
    line.match_indices('/').find_map(|(at, _)| {
        if line[..at].ends_with('~') && is_free(at - 1) {
            return Some(at - 1);
        }
        let (name, _) = line[at + 1..].split_once('/')?;
        (is_free(at) && ROOTS.contains(&name)).then_some(at)
    })
}

/// The parts of a path; `None` for what is none.
pub(super) fn parts(value: &str) -> Option<impl Iterator<Item = Range<usize>>> {
    let parts = || {
        let mut start = 0;
        value.split('/').map(move |part| {
            let at = start..start + part.len();
            start = at.end + 1;
            at
        })
    };
    (!value.contains("://") && is_place(value)).then(parts)
}

/// Whether `word` is a path or the address of something.
pub(super) fn is_place(word: &str) -> bool {
    word.contains("://") || (word.contains('/') && is_path(word))
}

fn is_path(value: &str) -> bool {
    if start(value) == Some(0) || value.starts_with("./") || value.starts_with("../") {
        return true;
    }
    // Blanks part the words of a sentence, not only those of a folder.
    if value.contains(char::is_whitespace) {
        return false;
    }
    // Parts that are words, the letters of these, and those of what is neither a
    // name nor a value.
    let (mut count, mut words, mut odd) = (0, 0, 0);
    for part in value.split('/') {
        if is_lone_secret(part) || is_random(part) {
            continue;
        }
        if is_word(part) {
            count += 1;
            words += part.len();
        }
        if !is_name(part) {
            odd += part.len();
        }
    }
    count >= 2 && words >= MIN_WORDS && odd * 2 <= words
}

fn is_word(part: &str) -> bool {
    part.len() >= 3 && (wordy(part) || !part.is_ascii())
}

/// Whether nobody would take `part` for a piece of a random value.
pub(super) fn is_folder(part: &str) -> bool {
    is_word(part) && is_name(part)
}

/// Whether `part` is made of words, capitals, numbers and the signs between them, or so
/// short that it says nothing.
fn is_name(part: &str) -> bool {
    part.split(['-', '_', '.', ' ', '@']).all(|piece| {
        let count = |test: fn(&u8) -> bool| piece.bytes().filter(test).count();
        let (digits, capitals) = (count(u8::is_ascii_digit), count(u8::is_ascii_uppercase));
        piece.len() <= 2
            || !piece.is_ascii()
            || [in_words(piece, 3), capitals].contains(&(piece.len() - digits))
    })
}

/// Bytes at the start of a value that are a word with a sign after it: those of
/// `cache-` in the name of a folder say nothing about what follows.
pub(super) fn word_before(value: &str) -> usize {
    let is_sign = |byte: u8| b"-_.".contains(&byte);
    let words = value
        .bytes()
        .take_while(|byte| byte.is_ascii_lowercase() || is_sign(*byte))
        .count();
    let end = value[..words].bytes().rposition(is_sign);
    let end = end.map_or(0, |at| at + 1);
    if in_words(&value[..end], 4) > 0 {
        end
    } else {
        0
    }
}

/// What of a labelled value is worth looking for elsewhere. Of a path that is
/// not what other paths have in common with it.
pub(super) fn random_parts(value: &str) -> Vec<&str> {
    let parts: Vec<&str> = match parts(value) {
        Some(parts) => parts.map(|at| &value[at]).collect(),
        None => vec![value],
    };
    parts.into_iter().filter(|part| is_random(part)).collect()
}

/// The values in `token`, which nothing names: itself, or parts of it if it is a path.
pub(super) fn lone_secrets(token: &str) -> Vec<Range<usize>> {
    // Nearly every line ends here: it has blanks, and no path begins it.
    if token.len() < MIN_LONE || (!token.starts_with(['/', '~', '.']) && token.contains(' ')) {
        return Vec::new();
    }
    let whole = is_lone_secret(token);
    // Less is enough for a part where nobody would take the whole for a path to begin
    // with.
    let is_secret = |part: &str| is_lone_secret(part) || (whole && is_random(part));
    let has_any = whole || token.split('/').any(is_secret);
    if !has_any {
        return Vec::new();
    }
    match parts(token) {
        Some(parts) => parts.filter(|at| is_secret(&token[at.clone()])).collect(),
        None if whole => std::iter::once(0..token.len()).collect(),
        None => Vec::new(),
    }
}

#[cfg(test)]
#[path = "paths_tests.rs"]
mod tests;
