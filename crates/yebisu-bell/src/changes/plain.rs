//! Opens files whose kind the repository chooses. Opening or reading a pipe
//! waits for its other end, and no time limit ends a thread that waits.

use std::{
    fs::{File, OpenOptions},
    io,
    os::unix::fs::OpenOptionsExt as _,
    path::Path,
};

/// `O_NONBLOCK`, with which opening a pipe does not wait.
const NO_WAIT: i32 = if cfg!(target_os = "linux") { 0o4000 } else { 4 };

/// Opens a plain file. What was opened is looked at, because a file may be
/// replaced after any look at its name.
pub(super) fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(NO_WAIT)
        .open(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}
