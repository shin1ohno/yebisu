use std::path::PathBuf;

/// What can stop a run. Broken rules of the program under test are not errors:
/// they are findings, see [`crate::oracle`]. No variant carries question text,
/// answers, tokens or keys, because these texts end up in public logs.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot {action} {}", path.display())]
    File {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot {action}")]
    Io {
        action: &'static str,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot start {what}")]
    Start {
        what: &'static str,
        #[source]
        source: std::io::Error,
    },
    /// `log` is the last line the program wrote before it had any question.
    #[error("the program did not become ready: {why}; the end of its log: {log}")]
    NotReady { why: &'static str, log: String },
    #[error("pairing failed: {0}")]
    Pairing(&'static str),
    #[error("{what} took longer than {seconds} s")]
    Timeout { what: &'static str, seconds: u64 },
    #[error("TLS failed")]
    Tls(#[from] rustls::Error),
    #[error("the server's certificate does not match the pairing code")]
    Pin,
    #[error("HTTP exchange failed")]
    Http(#[from] hyper::Error),
    #[error("cannot build an HTTP request")]
    Request(#[from] hyper::http::Error),
    #[error("a body is longer than {0} bytes")]
    TooLong(usize),
    #[error("{0} is not the JSON the contract describes")]
    Shape(&'static str),
    #[error("cannot write JSON")]
    Json(#[from] serde_json::Error),
    #[error("schedule {name}: {problem}")]
    Schedule { name: String, problem: String },
    #[error("cryptography failed: {0}")]
    Crypto(&'static str),
    #[error("the operating system gave no random bytes")]
    Random,
    #[error("a background task ended early")]
    Task,
    #[error("usage: {0}")]
    Usage(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
