//! What the crate can refuse.

/// A trace that cannot be replayed (`trace`).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("unknown trace code {0:?}")]
    UnknownCode(String),
    #[error("a trace holds at most {limit} codes")]
    TraceTooLong { limit: usize },
}

pub type Result<T> = std::result::Result<T, Error>;
