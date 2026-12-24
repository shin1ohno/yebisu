//! The crate root error. Messages name files, commands and addresses, never
//! question text, answers, tokens or keys.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] yebisu_bell_core::Error),
    #[error(transparent)]
    Certificates(#[from] crate::tls::Error),
    #[error(transparent)]
    Auth(#[from] crate::auth::Error),
    /// A file of the state directory could not be used.
    #[error("{action} {path}: {source}")]
    File {
        action: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    /// The phone-facing server could not take its address.
    #[error("listen on {address}: {source}")]
    Listen {
        address: std::net::SocketAddr,
        source: std::io::Error,
    },
    /// The operating system gave no random bytes.
    #[error("no random bytes from the system")]
    Random,
    /// A task of this process is gone, so the request cannot be decided.
    #[error("{0} has stopped")]
    Stopped(&'static str),
    /// Asked for something this host does not have (any more).
    #[error("no such {0}")]
    NotFound(&'static str),
    /// The other host cannot be reached now.
    #[error("the host cannot be reached")]
    HostUnreachable,
    /// The host has it, but cannot do this with it.
    #[error("{0}")]
    Unsupported(&'static str),
    /// This host decided against it; the text says why.
    #[error("{0}")]
    Refused(&'static str),
    /// Too much of the same at once; nothing was done.
    #[error("too many requests at once")]
    Busy,
    /// No decision came in time. The same request may be sent again.
    #[error("not decided yet")]
    Undecided,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
