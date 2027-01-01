//! How long a read or a write on a local socket may wait.
//!
//! macOS refuses to set that on a connection whose other end has closed it
//! (`EINVAL`), even while its last words wait to be read. Nothing waits on such
//! a connection any more: a read takes what is there and then the end, a write
//! fails at once. So the refusal is no error.

use rustix::io::Errno;
use std::{io, os::unix::net::UnixStream, time::Duration};

pub(crate) fn read(stream: &UnixStream, most: Duration) -> io::Result<()> {
    unless_closed(stream.set_read_timeout(Some(most)))
}

pub(crate) fn write(stream: &UnixStream, most: Duration) -> io::Result<()> {
    unless_closed(stream.set_write_timeout(Some(most)))
}

fn unless_closed(set: io::Result<()>) -> io::Result<()> {
    match set {
        // A duration of zero is the caller's mistake; that error has no number.
        Err(error) if Errno::from_io_error(&error) == Some(Errno::INVAL) => Ok(()),
        set => set,
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
