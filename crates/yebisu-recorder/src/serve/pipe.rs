//! Input and output that nobody can hold open for ever: a phone that lost its
//! network does not close anything.

use crate::{Error, Result};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::{Errno, read, write},
};
use std::{os::fd::AsFd, time::Duration};

/// How long a connection may do nothing.
pub const IDLE: Duration = Duration::from_secs(120);
const PIECE: usize = 64 << 10;
/// A pipe that says it is ready takes this much without making the writer wait.
const ATOMIC: usize = if cfg!(target_os = "linux") { 4096 } else { 512 };
const WHAT: &str = "the connection";

pub struct Pipe<I, O> {
    input: I,
    output: O,
    idle: Timespec,
}

impl<I: AsFd, O: AsFd> Pipe<I, O> {
    pub fn new(input: I, output: O, idle: Duration) -> Self {
        Self {
            input,
            output,
            idle: Timespec::try_from(idle).unwrap_or(Timespec {
                tv_sec: 120,
                tv_nsec: 0,
            }),
        }
    }

    /// What has come; `None` at the end, or when nothing came for too long.
    pub fn read(&mut self) -> Result<Option<Vec<u8>>> {
        let mut buffer = vec![0; PIECE];
        loop {
            if !ready(&self.input, PollFlags::IN, &self.idle)? {
                return Ok(None);
            }
            match read(&self.input, &mut buffer) {
                Ok(0) => return Ok(None),
                Ok(count) => {
                    buffer.truncate(count);
                    return Ok(Some(buffer));
                }
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(error) => return Err(Error::io(WHAT)(error.into())),
            }
        }
    }

    /// Writes everything; false when nobody takes it any more.
    pub fn write(&mut self, mut bytes: &[u8]) -> Result<bool> {
        while !bytes.is_empty() {
            if !ready(&self.output, PollFlags::OUT, &self.idle)? {
                return Ok(false);
            }
            match write(&self.output, &bytes[..bytes.len().min(ATOMIC)]) {
                Ok(count) => bytes = &bytes[count..],
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(Errno::PIPE | Errno::CONNRESET) => return Ok(false),
                Err(error) => return Err(Error::io(WHAT)(error.into())),
            }
        }
        Ok(true)
    }
}

/// Waits until something can be done; false when the time is over.
fn ready(file: &impl AsFd, what: PollFlags, idle: &Timespec) -> Result<bool> {
    loop {
        let mut wait = [PollFd::new(file, what)];
        match poll(&mut wait, Some(idle)) {
            Ok(0) => return Ok(false),
            // Also when the other side hung up; the next call says so.
            Ok(_) => return Ok(true),
            Err(Errno::INTR) => {}
            Err(error) => return Err(Error::io(WHAT)(error.into())),
        }
    }
}
