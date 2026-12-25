//! Why a question to a Herdr 1 server has no answer. No variant carries text
//! from a terminal.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The server is not there, or went away while it answered.
    #[error("the Herdr 1 socket failed: {0}")]
    Link(#[from] io::Error),
    /// The server did not answer in time.
    #[error("the Herdr 1 server did not answer in time")]
    Slow,
    #[error("a Herdr 1 answer is longer than {0} bytes")]
    TooLong(usize),
    /// An answer this version does not understand.
    #[error("a Herdr 1 answer is not what {0} answers")]
    Strange(&'static str),
    /// The pane closed between two questions.
    #[error("the pane is gone")]
    Gone,
    /// Rows or columns outside the pane: it was resized or lost history.
    #[error("the rows asked for are not there")]
    OutOfRange,
    /// The server refused; its code is one of a fixed set of words.
    #[error("the Herdr 1 server refused {0}")]
    Refused(&'static str),
}

impl Error {
    /// The answer failed for every pane alike: this round is over.
    pub fn is_link(&self) -> bool {
        matches!(self, Self::Link(_) | Self::Slow)
    }

    /// Nobody listens on the socket.
    pub fn is_absence(&self) -> bool {
        use io::ErrorKind::{ConnectionRefused, NotFound};
        matches!(self, Self::Link(error) if matches!(error.kind(), ConnectionRefused | NotFound))
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
