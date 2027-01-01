//! The panes and workspaces that a server makes, as it says them. The lists
//! come every half second; a pane that lives for less is in none of them.

use super::{
    api::{Api, PaneInfo, Workspace},
    error::{Error, Result},
};
use serde::{Deserialize, de::IgnoredAny};
use std::{
    io::{ErrorKind, Read},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

/// Bytes of one event.
const MAX_LINE: usize = 1 << 20;
/// Bytes taken in at one time; the rest waits in the socket.
const MAX_READ: usize = 4 << 20;
const CHUNK: usize = 16 << 10;
/// A server that does not take the question is asked again after this time.
const AGAIN: Duration = Duration::from_secs(5);

/// Something new in a server.
#[derive(Debug)]
pub enum News {
    Pane(Box<PaneInfo>),
    Workspace(Workspace),
}

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    data: Data,
    error: Option<IgnoredAny>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Data {
    pane: Option<Box<PaneInfo>>,
    workspace: Option<Workspace>,
}

/// The connection on which one server says what is new.
#[derive(Debug)]
pub struct Lifecycle {
    stream: Option<UnixStream>,
    line: Vec<u8>,
    /// The server took the question.
    answered: bool,
    again: Instant,
    /// How often it was lost.
    lost: u64,
}

impl Lifecycle {
    pub fn new(now: Instant) -> Self {
        Self {
            stream: None,
            line: Vec::new(),
            answered: false,
            again: now,
            lost: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    pub fn lost(&self) -> u64 {
        self.lost
    }

    /// Connects when there is no connection. What was made before is in the
    /// list that is asked for next.
    pub fn listen(&mut self, api: &Api, now: Instant) -> Result<()> {
        if self.is_open() || now < self.again {
            return Ok(());
        }
        self.again = now + AGAIN;
        let stream = api.follow()?;
        stream.set_nonblocking(true)?;
        self.stream = Some(stream);
        self.line.clear();
        self.answered = false;
        Ok(())
    }

    /// What was said since the last time. It never waits.
    pub fn read(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        if self.take(&mut news).is_err() {
            self.stream = None;
            self.lost += 1;
            if self.answered {
                self.again = Instant::now();
            }
        }
        news
    }

    fn take(&mut self, news: &mut Vec<News>) -> Result<()> {
        let Some(stream) = &mut self.stream else {
            return Ok(());
        };
        let mut chunk = [0; CHUNK];
        let mut taken = 0;
        while taken < MAX_READ {
            let read = match stream.read(&mut chunk) {
                Ok(0) => return Err(Error::Link(ErrorKind::UnexpectedEof.into())),
                Ok(read) => read,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(error) => return Err(error.into()),
            };
            taken += read;
            for part in chunk[..read].split_inclusive(|byte| *byte == b'\n') {
                if self.line.len() + part.len() > MAX_LINE {
                    return Err(Error::TooLong(MAX_LINE));
                }
                self.line.extend_from_slice(part);
                if part.ends_with(b"\n") {
                    let line: Line = serde_json::from_slice(&self.line)
                        .map_err(|_| Error::Strange("events.subscribe"))?;
                    self.line.clear();
                    if line.error.is_some() {
                        // Among them: more happened than the server keeps.
                        return Err(Error::Refused("events.subscribe"));
                    }
                    self.answered = true;
                    news.extend(line.data.workspace.map(News::Workspace));
                    news.extend(line.data.pane.map(News::Pane));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
