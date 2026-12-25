//! Searching the text on this iPad.
pub(crate) mod file;
pub(crate) mod hunt;
pub(crate) mod library;

use std::{ops::Range, sync::Arc, time::Duration};
use yebisu_recall::model::{Moment, Origin, Place, TerminalUid};

/// Where to search. The limit of an answer counts what is in here only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Scope {
    /// One saved host; else all of them.
    pub(crate) target: Option<Arc<str>>,
    /// Nothing older than this.
    pub(crate) from: Option<Moment>,
}

/// Hits one answer holds at most.
pub(crate) const MAX_HITS: usize = 500;

/// A line that was shown and has the words in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    /// The saved host it was recorded on.
    pub(crate) target: Arc<str>,
    pub(crate) uid: TerminalUid,
    pub(crate) name: Arc<str>,
    pub(crate) program: Arc<str>,
    pub(crate) origin: Origin,
    /// The first moment at which all of it was on the screen.
    pub(crate) at: Moment,
    pub(crate) seq: u64,
    /// The last moment at which it is known to have been there.
    pub(crate) until: Moment,
    pub(crate) text: Arc<str>,
    /// The bytes of `text` that match.
    pub(crate) range: Range<usize>,
    /// False for an imported record, which opens as text, and for a terminal
    /// whose replay no longer exists anywhere.
    pub(crate) replayable: bool,
}

impl Hit {
    pub(crate) fn place(&self) -> Place {
        Place {
            uid: self.uid,
            at: self.at,
            seq: self.seq,
        }
    }
}

/// The answer so far. Each one replaces the one before: it holds the older
/// hits too, the newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// Of the query it answers.
    pub(crate) generation: u64,
    pub(crate) hits: Arc<[Hit]>,
    /// Everything on this iPad was searched, or [`MAX_HITS`] were found.
    pub(crate) complete: bool,
    /// There are more, but not more than [`MAX_HITS`] are given.
    pub(crate) more: bool,
    /// Files that did not read. Those that are only damaged here come again.
    pub(crate) damaged: u32,
    /// Since the query arrived.
    pub(crate) took: Duration,
}

impl Found {
    fn nothing(generation: u64) -> Self {
        Self {
            generation,
            hits: Arc::default(),
            complete: true,
            more: false,
            damaged: 0,
            took: Duration::ZERO,
        }
    }
}

#[cfg(test)]
#[path = "search/indexed_tests.rs"]
mod indexed_tests;
#[cfg(test)]
#[path = "search/limits_tests.rs"]
mod limits_tests;
#[cfg(test)]
#[path = "search/search_tests.rs"]
mod tests;
