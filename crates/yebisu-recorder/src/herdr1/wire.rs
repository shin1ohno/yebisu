//! One question, one connection: the server answers the first line on a
//! connection and closes it. Several may be on their way at once, so a busy
//! host costs one round trip for all panes, not one for each.

use super::error::{Error, Result};
use crate::limits;
use rustix::{
    fd::OwnedFd,
    net::{AddressFamily, SocketAddrUnix, SocketType},
};
use std::{
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};

const CHUNK: usize = 16 << 10;

/// A question on its way.
#[derive(Debug)]
pub struct Asked {
    stream: UnixStream,
    end: Instant,
}

impl Asked {
    /// The connection itself, for the one question whose answer goes on.
    pub fn into_stream(self) -> UnixStream {
        self.stream
    }

    /// Waits for the line that answers it, and returns it without its end.
    pub fn answer(mut self, limit: usize) -> Result<Vec<u8>> {
        let mut answer = Vec::new();
        let mut chunk = [0; CHUNK];
        loop {
            let left = self.end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Slow);
            }
            limits::read(&self.stream, left)?;
            let read = match self.stream.read(&mut chunk) {
                Ok(0) => return Err(Error::Link(ErrorKind::UnexpectedEof.into())),
                Ok(read) => read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    return Err(Error::Slow);
                }
                Err(error) => return Err(error.into()),
            };
            let line = chunk[..read].iter().position(|byte| *byte == b'\n');
            let part = &chunk[..line.unwrap_or(read)];
            if answer.len() + part.len() > limit {
                return Err(Error::TooLong(limit));
            }
            answer.extend_from_slice(part);
            if line.is_some() {
                return Ok(answer);
            }
        }
    }
}

/// Connects and sends one line. It never waits for a server that stopped
/// taking connections: its queue is full, and an ordinary connect would block
/// on it for ever.
///
/// The server sleeps 100 ms when it takes a connection and finds no question
/// on it, so nothing at all happens between connecting and asking. On a busy
/// host it still wins that race now and then.
pub fn ask(socket: &Path, question: &[u8], patience: Duration) -> Result<Asked> {
    let address = SocketAddrUnix::new(socket).map_err(errno)?;
    let fd: OwnedFd =
        rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None).map_err(errno)?;
    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC).map_err(errno)?;
    let mut stream = UnixStream::from(fd);
    limits::write(&stream, patience)?;
    stream.set_nonblocking(true)?;
    let end = Instant::now() + patience;
    rustix::net::connect(&stream, &address).map_err(errno)?;
    let sent = match stream.write(question) {
        Ok(sent) => sent,
        Err(error) if error.kind() == ErrorKind::WouldBlock => 0,
        Err(error) => return Err(error.into()),
    };
    stream.set_nonblocking(false)?;
    stream.write_all(&question[sent..])?;
    Ok(Asked { stream, end })
}

fn errno(error: rustix::io::Errno) -> Error {
    Error::Link(error.into())
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
