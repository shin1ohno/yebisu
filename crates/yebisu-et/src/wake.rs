//! What the worker waits on: its socket, its next deadline, and a ring from
//! another thread. A pipe carries the ring, because poll(2) can wait on it
//! and on the socket at once, which a condition variable cannot, and because
//! `std::io::pipe` needs no unsafe code. Without it the worker would have to
//! return from its socket every few milliseconds to look for work.
//!
//! A ring only says "look again": whoever rings changes the session first.
//! Rings between two looks count once, so the pipe holds at most a byte or
//! two and neither end ever blocks on it.

use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::net::TcpStream;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

pub(crate) struct Wake {
    reader: PipeReader,
    writer: PipeWriter,
    /// A byte is in the pipe, or on its way into or out of it.
    rung: AtomicBool,
}

impl Wake {
    pub(crate) fn new() -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        Ok(Self {
            reader,
            writer,
            rung: AtomicBool::new(false),
        })
    }

    /// Ends the worker's current wait, or its next one. Call it after the
    /// change the worker is to see.
    pub(crate) fn ring(&self) {
        if self.rung.swap(true, Ordering::AcqRel) {
            return;
        }
        if (&self.writer).write_all(&[1]).is_err() {
            // Lets the next ring try again; until then the worker looks at
            // its next deadline.
            self.rung.store(false, Ordering::Release);
        }
    }

    /// Waits for a ring, for `socket` to have something to read (bytes, its
    /// end or an error), or until `until`; `None` is no limit. Returns
    /// whether the socket has something. It may also return early, on a
    /// signal, so the caller looks again either way.
    pub(crate) fn wait(
        &self,
        socket: Option<&TcpStream>,
        until: Option<Instant>,
    ) -> io::Result<bool> {
        let timeout = until
            .map(|until| Timespec::try_from(until.saturating_duration_since(Instant::now())))
            .transpose()
            .map_err(io::Error::other)?;
        let ring = self.reader.as_fd();
        let mut polled = [
            PollFd::from_borrowed_fd(ring, PollFlags::IN),
            PollFd::from_borrowed_fd(socket.map_or(ring, AsFd::as_fd), PollFlags::IN),
        ];
        // Never the ring twice: Darwin reports only the last of two entries
        // with one descriptor, and the ring would stay unanswered.
        let entries = if socket.is_some() { 2 } else { 1 };
        match poll(&mut polled[..entries], timeout.as_ref()) {
            Ok(_) => {}
            Err(Errno::INTR) => return Ok(false),
            Err(error) => return Err(error.into()),
        }
        let [rung, readable] = polled.map(|fd| !fd.revents().is_empty());
        if rung {
            self.answer()?;
        }
        Ok(socket.is_some() && readable)
    }

    /// Empties the pipe, then lets the next ring write again. In this order a
    /// ring that finds `rung` set needs no byte of its own: the worker has
    /// not looked at the session since.
    fn answer(&self) -> io::Result<()> {
        match (&self.reader).read(&mut [0_u8; 64]) {
            Ok(_) => {
                self.rung.store(false, Ordering::Release);
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
