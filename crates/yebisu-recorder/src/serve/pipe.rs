//! Input and output that nobody can hold open for ever: a phone that lost its
//! network does not close anything.

use crate::{Error, Result};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::{Errno, read, write},
    pipe::pipe,
};
use std::{
    os::fd::AsFd,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// How long a connection may do nothing.
pub const IDLE: Duration = Duration::from_secs(120);
const PIECE: usize = 64 << 10;
/// A pipe that says it is ready takes this much without making the writer wait.
const ATOMIC: usize = if cfg!(target_os = "linux") { 4096 } else { 512 };
const WHAT: &str = "the connection";

pub struct Pipe<I, O> {
    input: I,
    output: O,
    idle: Duration,
    /// When the last request was answered.
    served: Instant,
    /// What came during [`Self::watch`], and whether that was the end.
    ahead: Vec<u8>,
    ended: bool,
}

impl<I: AsFd, O: AsFd> Pipe<I, O> {
    pub fn new(input: I, output: O, idle: Duration) -> Self {
        Self {
            input,
            output,
            idle,
            served: Instant::now(),
            ahead: Vec::new(),
            ended: false,
        }
    }

    /// The time runs anew: a whole request was answered. A byte now and then is
    /// none, or a connection could be held open for ever.
    pub fn served(&mut self) {
        self.served = Instant::now();
    }

    /// What has come; `None` at the end, or when no request came for too long.
    pub fn read(&mut self) -> Result<Option<Vec<u8>>> {
        if !self.ahead.is_empty() {
            return Ok(Some(std::mem::take(&mut self.ahead)));
        }
        if self.ended {
            return Ok(None);
        }
        let mut buffer = vec![0; PIECE];
        loop {
            let left = self.idle.saturating_sub(self.served.elapsed());
            if left.is_zero() || !ready(&self.input, PollFlags::IN, left)? {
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

    /// Does some work that takes long, and sets `gone` when the input ends before it
    /// is done: then nobody waits for the answer.
    pub fn watch<T>(&mut self, gone: &AtomicBool, work: impl FnOnce() -> T) -> Result<T>
    where
        I: Sync,
    {
        // It closes when the work is done, which wakes the other thread.
        let (woken, done) = pipe().map_err(|error| Error::io(WHAT)(error.into()))?;
        let (input, ahead, ended) = (&self.input, &mut self.ahead, &mut self.ended);
        Ok(thread::scope(|scope| {
            scope.spawn(move || {
                *ended = !wait_for(input, &woken, ahead);
                if *ended {
                    gone.store(true, Ordering::Relaxed);
                }
            });
            let answer = work();
            drop(done);
            answer
        }))
    }

    /// Writes everything; false when nobody takes it any more.
    pub fn write(&mut self, mut bytes: &[u8]) -> Result<bool> {
        while !bytes.is_empty() {
            if !ready(&self.output, PollFlags::OUT, self.idle)? {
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

/// Takes in what comes until `done` is closed. False when the input has ended.
fn wait_for(input: &impl AsFd, done: &impl AsFd, ahead: &mut Vec<u8>) -> bool {
    let mut buffer = [0; 4096];
    loop {
        // Requests that nobody has answered yet: no iPad sends so many at once.
        let wanted = match ahead.len() < PIECE {
            true => PollFlags::IN,
            false => PollFlags::empty(),
        };
        let mut wait = [PollFd::new(input, wanted), PollFd::new(done, PollFlags::IN)];
        match poll(&mut wait, None) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            // The next read says what is wrong.
            Err(_) => return true,
        }
        if !wait[1].revents().is_empty() {
            return true;
        }
        let input_says = wait[0].revents();
        if wanted.is_empty() && !input_says.is_empty() {
            return false;
        }
        if !input_says.is_empty() {
            match read(input, &mut buffer) {
                Ok(0) => return false,
                Ok(count) => ahead.extend_from_slice(&buffer[..count]),
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(_) => return false,
            }
        }
    }
}

/// Waits until something can be done; false when the time is over.
fn ready(file: &impl AsFd, what: PollFlags, idle: Duration) -> Result<bool> {
    let until = Instant::now() + idle;
    loop {
        let mut wait = [PollFd::new(file, what)];
        let left = until.saturating_duration_since(Instant::now());
        let left = Timespec::try_from(left).unwrap_or(Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        });
        match poll(&mut wait, Some(&left)) {
            Ok(0) => return Ok(false),
            // Also when the other side hung up; the next call says so.
            Ok(_) => return Ok(true),
            Err(Errno::INTR) => {}
            Err(error) => return Err(Error::io(WHAT)(error.into())),
        }
    }
}
