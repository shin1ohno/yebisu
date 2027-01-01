//! The crate root error: every fallible call in yebisu-recall returns [`Result`].
//!
//! No variant carries terminal content, so an error can be logged as it is.

/// Why reading or building a recording failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Input ended inside a value.
    #[error("input ends inside {0}")]
    Truncated(&'static str),
    /// A declared length or count is above its bound.
    #[error("{what} declares {got}, above the limit of {limit}")]
    TooLarge {
        what: &'static str,
        got: u64,
        limit: u64,
    },
    /// Bytes that no version of this format writes.
    #[error("invalid {0}")]
    Invalid(&'static str),
    /// A file written by a newer version than this one reads.
    #[error("{what} has version {version}, which this build cannot read")]
    Version { what: &'static str, version: u32 },
    /// The system refused to read a file, to compress or to give random bytes.
    #[error("the system failed: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
