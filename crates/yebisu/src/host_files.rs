//! Read-only access to files of the connected host
//! (docs/host-files.md). Everything a host answers is untrusted data.

// keep-sorted start
pub(crate) mod language;
pub(crate) mod lexer;
pub(crate) mod listing;
pub(crate) mod markdown;
pub(crate) mod path;
pub(crate) mod picture;
pub(crate) mod preview;
pub(crate) mod reader;
pub(crate) mod script;
pub(crate) mod selection;
#[cfg(target_os = "ios")]
mod ssh;
pub(crate) mod text;
// keep-sorted end

pub(crate) use path::HostPath;

/// The largest file read.
pub(crate) const MAX_FILE: usize = 8 * 1024 * 1024;

/// Why the host's files cannot be shown. The texts are fixed, except for
/// what `text::line` made safe.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Error {
    #[error("No such file, or no permission to see it")]
    Missing,
    #[error("This is a folder")]
    Folder,
    #[error("This is not a regular file")]
    Special,
    #[error("No permission to read it")]
    Denied,
    #[error("Larger than 8 MB, so it is not read")]
    TooLarge,
    #[error("The host could not run the reader")]
    Host,
    #[error("The host did not answer in time")]
    Timeout,
    #[error("Another read is still ending. Try again.")]
    Busy,
    #[error("The connection changed. Refresh to read again.")]
    Changed,
    #[error("Cancelled")]
    Cancelled,
    #[error("{0}")]
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    Ssh(String),
}

/// How the app runs a script on a host: over SSH on iPadOS. Tests set
/// their own.
pub(crate) fn runner() -> Option<reader::Run> {
    #[cfg(target_os = "ios")]
    {
        Some(ssh::run())
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

#[cfg(test)]
#[path = "host_files/test_support.rs"]
pub(crate) mod test_support;
