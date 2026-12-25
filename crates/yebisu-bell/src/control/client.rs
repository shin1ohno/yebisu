//! The command's side of `control.sock`: blocking calls, because a command does
//! one thing.

use super::{Reply, Request, SOCKET, Verdict};
use crate::{Error, Result, paths, paths::StateDir};
use serde::Serialize;
use std::{
    io::{self, BufRead as _, BufReader, ErrorKind, Write as _},
    os::unix::net::UnixStream,
};

/// A request on its way.
#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    replies: BufReader<UnixStream>,
}

/// The other way of the connection, for a thread that waits for the keyboard.
#[derive(Debug)]
pub struct Answerer(UnixStream);

impl Client {
    /// Sends `request` to the program that runs on `state`; `None` when none does.
    pub fn send(state: &StateDir, request: &Request) -> Result<Option<Self>> {
        let path = state.path().join(SOCKET);
        let failed = || paths::failed("reach the running program over", &path);
        let mut stream = match UnixStream::connect(&path) {
            Ok(stream) => stream,
            // No socket, or one that a run left behind when it was killed.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(failed()(error)),
        };
        write(&mut stream, request).map_err(failed())?;
        let replies = BufReader::new(stream.try_clone().map_err(failed())?);
        Ok(Some(Self { stream, replies }))
    }

    /// The next reply. A refusal of the program is an error with its words.
    pub fn reply(&mut self) -> Result<Reply> {
        let mut line = String::new();
        if !matches!(self.replies.read_line(&mut line), Ok(1..)) {
            return Err(Error::Stopped("the running program"));
        }
        match serde_json::from_str(&line) {
            Ok(Reply::Failed { error }) => Err(Error::Program(error)),
            Ok(reply) => Ok(reply),
            Err(_) => Err(Error::Unsupported(
                "the running yebisu-bell is another version; restart it",
            )),
        }
    }

    pub fn answerer(&self) -> Result<Answerer> {
        self.stream
            .try_clone()
            .map(Answerer)
            .map_err(|_| Error::Stopped("the running program"))
    }
}

impl Answerer {
    pub fn send(&mut self, verdict: &Verdict) -> Result<()> {
        write(&mut self.0, verdict).map_err(|_| Error::Stopped("the running program"))
    }
}

fn write(stream: &mut UnixStream, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line)
}
