//! The crate's error type.
use thiserror::Error;

/// Everything this crate can refuse. No variant carries text from a host, a
/// draft or a snippet, so an error can be logged and shown.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("{0} is not valid")]
    Invalid(&'static str),
    #[error("{what} is over its limit of {limit}")]
    TooLarge { what: &'static str, limit: usize },
    #[error("{0} is full")]
    Full(&'static str),
    #[error("{0} was not found")]
    Missing(&'static str),
    #[error("this file was written by a newer version")]
    NewerVersion,
    #[error("already sent")]
    AlreadySent,
    #[error("{0} is not ready")]
    NotReady(&'static str),
    #[error("this SSH target cannot be used: {0}")]
    Target(&'static str),
    #[error("{0} was changed by another client")]
    Conflict(&'static str),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
