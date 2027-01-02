//! Why a service did not start. No text comes from the system.
use thiserror::Error;

#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum Error {
    /// Another panel is on the screen.
    #[error("another panel is open")]
    Busy,
    /// The window has no view controller, or this is not the main thread.
    #[error("the window cannot show it")]
    NoWindow,
    /// The system refused to start a thread.
    #[error("the service did not start")]
    Thread,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
