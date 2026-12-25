//! The crate root error. No variant carries typed text or screen content.

/// Why the page's terminal refused a call.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("the key event is not one the app sends: {0}")]
    Event(#[from] serde_json::Error),
    #[error(transparent)]
    Predict(#[from] yebisu_predict::Error),
    #[error(transparent)]
    Size(#[from] sheprd_backend::Error),
    // keep-sorted end
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
