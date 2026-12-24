/// Why a terminal server could not be asked, or refused. No variant carries
/// text from a terminal.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("the terminal server closed the connection")]
    Closed,
    #[error("the terminal server belongs to another user")]
    Foreign,
    #[error("the terminal server: {0}")]
    Io(#[from] std::io::Error),
    #[error("the terminal server refused: {0}")]
    Refused(Code),
    /// Another server answers there now; nothing was asked of it.
    #[error("the terminal server was replaced")]
    Replaced,
    #[error("the terminal server sent {0}")]
    Response(&'static str),
    #[error("the terminal server did not answer in time")]
    Timeout,
    #[error("the terminal server speaks another protocol generation")]
    Unsupported,
    // keep-sorted end
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A server's error word, such as `pane_not_found`. Only its word is kept:
/// the message beside it may quote what was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code(String);

impl Code {
    pub fn new(word: &str) -> Self {
        let plain = |character: &char| character.is_ascii_alphanumeric() || *character == '_';
        Self(word.chars().filter(plain).take(40).collect())
    }

    pub fn is(&self, word: &str) -> bool {
        self.0 == word
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(if self.0.is_empty() {
            "no reason given"
        } else {
            &self.0
        })
    }
}

impl Error {
    pub(crate) fn refused(&self, word: &str) -> bool {
        matches!(self, Self::Refused(code) if code.is(word))
    }

    /// Nothing listens there: a stopped server leaves its socket behind.
    pub(crate) fn nobody_home(&self) -> bool {
        use std::io::ErrorKind::{ConnectionRefused, NotFound};
        matches!(self, Self::Io(error) if matches!(error.kind(), ConnectionRefused | NotFound))
    }
}
