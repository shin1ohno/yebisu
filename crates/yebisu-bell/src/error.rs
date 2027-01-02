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
    /// A terminal server of this host did not do what was asked.
    #[error(transparent)]
    Herdr(#[from] crate::herdr::Error),
    /// The Codex app server of this user cannot be used.
    #[error(transparent)]
    Codex(#[from] crate::source::codex::Error),
    /// The link to another host, or what that host said.
    #[error(transparent)]
    Link(#[from] crate::link::Error),
    /// Git could not tell what changed.
    #[error(transparent)]
    Changes(#[from] crate::changes::Error),
    /// The owner's push key, its settings or a device token are not usable.
    #[error("the push credentials cannot be used: {0}")]
    PushKey(#[from] sheprd_apns::Error),
    #[error("could not set up TLS")]
    Tls(#[source] rustls::Error),
    /// Anything but a server on this machine would see tokens in the clear.
    #[error("a trial endpoint must be http://127.0.0.1:PORT")]
    TrialEndpoint,
    /// This host decided against it; the text says why.
    #[error("{0}")]
    Refused(&'static str),
    /// Too much of the same at once; nothing was done.
    #[error("too many requests at once")]
    Busy,
    /// The service manager of this host did not do what was asked.
    #[error("{program}: {reason}")]
    Command {
        program: &'static str,
        reason: String,
    },
    /// What the running program said to a command.
    #[error("{0}")]
    Program(String),
    /// No decision came in time. The same request may be sent again.
    #[error("not decided yet")]
    Undecided,
    /// Claude Code's settings are not in a form that can be edited safely.
    #[error("{path} was not changed: {reason}")]
    Settings { path: PathBuf, reason: &'static str },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
