//! The crate root error.

/// Why a catalog, a record or a session could not be used.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("catalog: {0}")]
    Catalog(String),
    #[error("event {found} follows event {previous}: the record is out of order")]
    Order { previous: u64, found: u64 },
    #[error("no gesture is running")]
    Finished,
    #[error("the running gesture has no question {0}")]
    UnknownQuestion(String),
    #[error("question {0} is not asked now")]
    NotAsked(String),
    #[error("question {question} has no choice {choice}")]
    UnknownChoice { question: String, choice: String },
    #[error("gesture {0} was not done yet")]
    NotBehind(String),
    #[error("the saved session belongs to catalog {found}, not {expected}")]
    OtherCatalog { expected: String, found: String },
}

pub type Result<T> = std::result::Result<T, Error>;
