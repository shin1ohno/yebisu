//! What the settings page says about the selected host's file. Fixed strings
//! only: no host text, no error text, no file bytes beyond the allowlisted field.
use super::{Error, FileState, State, availability::Availability, service::Status};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Display {
    pub(crate) path: String,
    pub(crate) status: String,
    pub(crate) detail: Option<String>,
}

const READING: &str = "Reading host settings…";

/// `host` and `live_generation` are the selected connection right now: a reply
/// for any other host or generation is not shown.
pub(crate) fn display(
    connected: bool,
    host: &str,
    live_generation: u64,
    status: &Status,
    selected_path: Option<&str>,
) -> Display {
    let path = selected_path.map_or_else(
        || "File path unavailable".to_owned(),
        |path| format!("File: {path}"),
    );
    let (text, detail) = text(connected, host, live_generation, status);
    Display {
        path,
        status: text,
        detail,
    }
}

fn text(
    connected: bool,
    host: &str,
    live_generation: u64,
    status: &Status,
) -> (String, Option<String>) {
    if !connected {
        return (Availability::Disconnected.message().to_owned(), None);
    }
    if let Some(error) = &status.unavailable {
        return (Availability::of(error).message().to_owned(), None);
    }
    let State::Finished(snapshot) = &status.state else {
        return (READING.to_owned(), None);
    };
    if snapshot.identity.host.as_str() != host
        || snapshot.identity.connection_generation != live_generation
    {
        return (READING.to_owned(), None);
    }
    match &snapshot.file {
        FileState::Missing => ("No settings file at this path".to_owned(), None),
        FileState::Parsed(known) => (
            "Read-only snapshot of the file".to_owned(),
            Some(match known.pane_history {
                Some(true) => "experimental.pane_history = true".to_owned(),
                Some(false) => "experimental.pane_history = false".to_owned(),
                None => "experimental.pane_history is not set in this file".to_owned(),
            }),
        ),
        FileState::Failed(error) => (failure(error).to_owned(), None),
    }
}

fn failure(error: &Error) -> &'static str {
    match error {
        Error::TooLarge => "The file is larger than 64 KiB",
        Error::InvalidUtf8 | Error::InvalidToml | Error::InvalidField => {
            "The file is not valid settings TOML"
        }
        Error::PermissionDenied => "The file is not readable by this login",
        Error::UnsafePath | Error::Symlink | Error::NotRegular => {
            "The path is not a plain file reachable without links"
        }
        Error::Timeout => "The read took longer than 20 seconds",
        Error::Cancelled => "The read was cancelled",
        Error::ChangedDuringRead => "The file changed while it was read",
        Error::Transport => "The connection to the host failed",
        Error::ProtocolError | Error::UnknownReaderFailure => {
            "The reader returned an unexpected result"
        }
        other => Availability::of(other).message(),
    }
}

#[cfg(test)]
#[path = "display_tests.rs"]
mod tests;
