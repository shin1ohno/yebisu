//! Marker words: what a practice host prints so that the record can say which
//! picture was painted. A word counts only between both of its brackets, so one
//! that is cut off or half covered by other text is none.
const OPEN: char = '【';
const CLOSE: char = '】';

/// The text a host prints for `word`.
pub(crate) fn line(word: &str) -> String {
    format!("{OPEN}{word}{CLOSE}")
}

/// The marker words in a row of a practice host's screen.
// The recorder's `frame` reads it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn words(row: &str) -> Vec<&str> {
    let parts = row.split(OPEN).skip(1);
    parts
        .filter_map(|part| part.split_once(CLOSE).map(|(word, _)| word))
        .filter(|word| !word.is_empty())
        .collect()
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
