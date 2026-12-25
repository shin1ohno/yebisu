//! What a person typed, ready to be compared with folded text.

use super::marked::{LEAD, is_mark, mark, tail, unmark};
use crate::normal::fold;
use memchr::memmem::Finder;
use std::sync::Arc;

/// What to look for. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Query(pub(super) Arc<Words>);

#[derive(Debug)]
pub(super) struct Words {
    /// As typed, if it has signs that hits may agree with.
    pub signed: Option<String>,
    /// Folded.
    pub text: String,
    /// The end of it, which the unit in which a match ends holds with its lead:
    /// marked, as it was indexed, and folded.
    pub marked: String,
    pub end: Finder<'static>,
    pub whole: Finder<'static>,
}

impl Query {
    /// `None` when nothing is left to look for: blanks, frames and signs count
    /// for nothing.
    pub fn new(typed: &str) -> Option<Self> {
        let mut text = String::new();
        fold(typed, &mut text);
        if text.is_empty() {
            return None;
        }
        let mut whole = String::new();
        mark(typed, &mut whole);
        let marked = tail(&whole, LEAD + 1).to_owned();
        let mut end = String::new();
        unmark(&marked, &mut end);
        Some(Self(Arc::new(Words {
            signed: whole.contains(is_mark).then(|| typed.to_owned()),
            end: Finder::new(&end).into_owned(),
            whole: Finder::new(&text).into_owned(),
            text,
            marked,
        })))
    }

    /// Whether every line that holds this phrase holds the other one too. So
    /// when nothing was found for that one, nothing will be for this one.
    pub fn extends(&self, other: &Self) -> bool {
        self.0.text.contains(&other.0.text)
    }

    /// Whether hits differ in [`Rank::agrees`].
    pub fn has_signs(&self) -> bool {
        self.0.signed.is_some()
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "query_tests.rs"]
mod tests;
