//! The crate root error. No variant carries terminal content, a message from the
//! core or a value from a record, so an error can be logged as it is.

use std::borrow::Cow;

/// Why recording, storing or serving failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The system refused a file, a socket or a thread.
    #[error("{what}: {source}")]
    Io {
        what: &'static str,
        source: std::io::Error,
    },
    /// A recording's own bytes are damaged or too large.
    #[error(transparent)]
    Recall(#[from] yebisu_recall::Error),
    /// The core said something its protocol does not allow.
    #[error("herdr-core sent an invalid {0}")]
    Protocol(&'static str),
    /// The core speaks a protocol this recorder does not know.
    #[error("herdr-core has protocol generation {0}, which this recorder does not know")]
    Generation(u32),
    /// The connection to the core is over.
    #[error("the connection to herdr-core ended")]
    Disconnected,
    /// More facts wait for the worker than may be kept in memory.
    #[error("the recorder cannot keep up with herdr-core")]
    Overloaded,
    /// A thread of the recorder ended in a panic.
    #[error("the {0} thread failed")]
    Thread(&'static str),
    /// The masking rules could not be made ready; nothing is recorded then.
    #[error(transparent)]
    Mask(#[from] crate::mask::Error),
    /// Session records could not be read, or what was read of them not kept.
    #[error(transparent)]
    Import(#[from] crate::import::Error),
    /// The store took no more, or this event came after one it did not take.
    #[error("the recording was not kept")]
    NotKept,
    /// Nobody recorded the terminal, or it was forgotten.
    #[error("no such terminal is recorded here")]
    NoSuchTerminal,
    /// Whoever asked has gone.
    #[error("nobody waits for the answer any more")]
    Unwanted,
    /// Something a person has to know or do, in words made here.
    #[error("{0}")]
    Refused(Cow<'static, str>),
}

impl Error {
    /// For `map_err`: names what was being done when the system refused.
    pub fn io(what: &'static str) -> impl FnOnce(std::io::Error) -> Self {
        move |source| Self::Io { what, source }
    }

    pub fn refused(why: impl Into<Cow<'static, str>>) -> Self {
        Self::Refused(why.into())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
