//! Substring search over a year of lines, and the lines themselves.
//!
//! Lines go into immutable files of at most about 128 MB of text. New text is a
//! new small file; the host merges files and rewrites those that hold a
//! forgotten terminal. Reading needs neither C, threads nor a file system: a
//! [`Source`] gives bytes, [`IndexFile`] is one file, and [`Hunt`] says what to
//! read in many of them and puts the hits in one order.
//!
//! ```text
//! frames     one zstd frame per unit, the newest unit first
//! buckets    grams and, for each, the units that contain it, by gram
//! directory  streams, units, the first gram of each bucket
//! foot       length and checksum of the directory, version, "YRIX"
//! ```
//!
//! - A **stream** is the text of one terminal or one imported session record.
//! - A **unit** ([`unit`]) is a stretch of a stream, about 8 KiB as [`normal`]
//!   folds it: the original lines with their places. Search folds it again.
//! - A **gram** ([`gram`]) is a few folded characters in a row. The units that
//!   hold every gram of a phrase may hold the phrase; reading them decides. So a
//!   file never gives a false hit, and never misses one.
//! - Lines that stood directly under one another are searched as one text. A
//!   match belongs to the line in which it ends.
//!
//! Every number in a file is untrusted, and every part has a checksum. A file
//! with larger units or a larger directory than a writer makes is refused.
//!
//! [`normal`]: crate::normal

mod bits;
#[cfg(feature = "write")]
mod build;
#[cfg(feature = "write")]
mod cut;
mod directory;
mod file;
mod gram;
mod hit;
mod hunt;
mod marked;
mod query;
mod scan;
mod source;
mod unit;

#[cfg(feature = "write")]
pub use build::{Builder, FULL, rewrite};
pub use file::{IndexFile, Stream};
pub use hit::{Hit, Rank};
pub use hunt::{Done, Extent, Found, Hunt, Limits, Task};
pub use query::Query;
pub use source::Source;
#[cfg(feature = "seal")]
pub use source::{Cache, Sealed};

use crate::Error;

/// What any damage in an index file is called.
const BAD: Error = Error::Invalid("index file");

#[cfg(all(test, feature = "write"))]
#[path = "index_tests.rs"]
mod tests;
