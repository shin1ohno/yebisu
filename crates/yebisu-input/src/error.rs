//! What the crate can refuse.

/// A copied trace that cannot be read (`trace::text`). It is somebody else's
/// text, so a message names the place of a word and never the word.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("this is not a trace of version {version}")]
    NotATrace { version: u32 },
    #[error("word {at} of the trace is unknown")]
    UnknownWord { at: usize },
    #[error("the trace ends before its entries begin")]
    NoEntries,
    #[error("a trace has at most {limit} {what}")]
    TraceTooLong { limit: usize, what: &'static str },
}

pub type Result<T> = std::result::Result<T, Error>;
