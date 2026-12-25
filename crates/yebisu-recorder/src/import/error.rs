//! Why an import stopped. No variant carries the content of a record.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot {what}: {source}")]
    Io {
        what: &'static str,
        source: io::Error,
    },
    /// Everything below the agents' directories is shipped by the owner's
    /// session search, so our own files must never be there.
    #[error("the import state must be outside the directories of Claude Code and Codex")]
    StateInside,
    /// A `..` behind a directory that does not exist leads nowhere certain.
    #[error("the path of the import state cannot be followed")]
    StatePath,
    /// The recorder and the `import` command, or two recorders.
    #[error("another import is running")]
    Busy,
    /// The receiver could not make the lines durable; the cursors stay behind.
    #[error("the receiver did not keep the imported lines: {0}")]
    NotKept(io::Error),
    #[error("cannot write the import state: {0}")]
    State(serde_json::Error),
    /// One of this module's own fixed patterns.
    #[error("invalid pattern: {0}")]
    Pattern(#[from] regex::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Names what was being done when the system refused.
pub(super) fn io(what: &'static str) -> impl FnOnce(io::Error) -> Error {
    move |source| Error::Io { what, source }
}
