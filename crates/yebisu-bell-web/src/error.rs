//! The crate root error.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] yebisu_bell_core::Error),
    #[error("bad request: {0}")]
    Request(#[from] serde_json::Error),
    #[error("{0}")]
    Stage(&'static str),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
