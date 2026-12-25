/// Why the app server could not be used. No variant carries what it sent.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    /// Whatever it was about is asked for again after the next connect.
    #[error("a part of the Codex source broke")]
    Broken,
    #[error("the Codex app server closed the connection")]
    Closed,
    #[error("the Codex app server belongs to another user")]
    Foreign,
    #[error("the Codex app server: {0}")]
    Io(#[from] std::io::Error),
    #[error("the Codex app server sent {0}")]
    Protocol(&'static str),
    #[error("the Codex app server did not answer in time")]
    Timeout,
    // keep-sorted end
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
