//! The crate root error.

use std::{io, path::PathBuf};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error(transparent)]
    Core(#[from] sheprd_core_client::Error),
    #[error("the program ended before the script did: {0}")]
    Ended(String),
    #[error("the engine refused a frame")]
    Engine(#[from] yebisu_predict::Error),
    #[error("{}", path.display())]
    File {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("invalid JSON")]
    Json(#[from] serde_json::Error),
    #[error("{} line {line}: {reason}", path.display())]
    Recording {
        path: PathBuf,
        line: usize,
        reason: String,
    },
    #[error("invalid pattern")]
    Regex(#[from] regex::Error),
    #[error("script: {0}")]
    Script(String),
    #[error(transparent)]
    Size(#[from] sheprd_backend::Error),
    #[error("timed out: {0}")]
    Timeout(String),
    #[error("{0}")]
    Usage(String),
    // keep-sorted end
}

impl Error {
    /// `io::Error` with the file it happened on.
    pub fn at(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        let path = path.into();
        move |source| Self::File { path, source }
    }
}
