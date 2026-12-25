//! The text of everything that was recorded or imported, ready to be searched.
//!
//! - `lines`: the lines of one segment, without those of the one before it;
//! - [`Indexer`]: every closed segment becomes a small index file;
//! - [`merge`]: many small files become few large ones;
//! - [`search`]: a phrase in all of them, and in what is not in any file yet;
//! - [`records`]: session records of Claude Code and Codex become index files, too.
//!
//! Nothing of a recording stays in memory between two segments: an extractor
//! that begins anew first reads the segment before, and what that one said is
//! left out. So a restart at any point costs work and never a line.

mod indexer;
mod lines;
pub mod merge;
pub mod records;
pub mod search;

pub use indexer::Indexer;
pub(crate) use lines::Rest;

use yebisu_recall::model::Record;

/// Bytes of a record that is kept beside its text.
const MAX_WORDS: usize = 4 << 10;

/// What tells a terminal from others once its recording is gone: arguments and
/// labels only as far as they are short.
fn slim(record: &Record) -> Record {
    let mut left = MAX_WORDS;
    let mut fits = |text: &str| {
        let fits = text.len() <= left;
        left = left.saturating_sub(text.len());
        fits
    };
    let mut record = record.clone();
    let argv = record.argv.iter().take_while(|word| fits(word)).count();
    record.argv.truncate(argv);
    record.labels.retain(|key, value| fits(key) && fits(value));
    record
}

/// A cache for one piece of work on index files.
fn cache(bytes: usize) -> std::sync::Arc<yebisu_recall::index::Cache> {
    yebisu_recall::index::Cache::new(bytes)
}

#[cfg(test)]
#[path = "text/text_tests.rs"]
mod tests;
