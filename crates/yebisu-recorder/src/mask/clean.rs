//! What was judged before and is no secret. A program that draws its screen
//! again and again shows the same rows each time, and the rules say the same of
//! them each time.
//!
//! Kept are hashes with a key of this process, and only of what no rule had
//! anything to say about. Anything else is judged as if it were new, but for
//! the search for anchors.

use super::{page::mix, rules::Wants};
use std::hash::{BuildHasher, RandomState};

/// Hashes kept; a newer one takes the place of an older one.
const KEPT: usize = 1 << 11;
/// Lines whose anchors are kept.
const ASKED: usize = 1 << 8;

/// What was asked. The same text can be clean for one question only.
#[derive(Debug, Clone, Copy)]
pub(super) enum Question {
    /// All rules, on a page as a whole.
    Page = 1,
    /// The patterns that a line asks for.
    Line,
    /// Other readings of a line.
    Reading,
    /// Whether a line ends in the beginning of a value.
    Open,
    /// Whether a line says anything on any page.
    Quiet,
    /// Whether two rows may be one text, and that they may.
    Joins,
    MayJoin,
    /// Whether blanks part rows into columns with a value in one of them.
    Columns,
    /// Whether a row names a value in another one.
    Names,
}

/// A question about a text, and what else the answer depends on.
pub(super) fn key(question: Question, text: u64, about: u64) -> u64 {
    mix(mix(text, question as u64), about).max(1)
}

/// Two numbers as one.
pub(super) fn both(one: u64, other: u64) -> u64 {
    mix(mix(1, one), other)
}

#[derive(Default)]
pub(super) struct Clean {
    known: Vec<u64>,
    /// The rules that lines ask for which are not quiet.
    asked: Vec<(u64, Wants)>,
    keys: RandomState,
}

impl Clean {
    pub fn has(&self, key: u64) -> bool {
        self.known.get(key as usize % KEPT) == Some(&key)
    }

    pub fn add(&mut self, key: u64) {
        if self.known.is_empty() {
            self.known.resize(KEPT, 0);
        }
        self.known[key as usize % KEPT] = key;
    }

    pub fn wants(&self, key: u64) -> Option<Wants> {
        let kept = self.asked.get(key as usize % ASKED);
        kept.filter(|(known, _)| *known == key)
            .map(|(_, wants)| *wants)
    }

    pub fn keep_wants(&mut self, key: u64, wants: Wants) {
        if self.asked.is_empty() {
            self.asked.resize(ASKED, (0, 0));
        }
        self.asked[key as usize % ASKED] = (key, wants);
    }

    /// The hash of a short text that no row has kept.
    pub fn hash(&self, text: &str) -> u64 {
        self.keys.hash_one(text)
    }
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;
