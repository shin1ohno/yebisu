//! The wake end of a thread that sleeps in poll(2) on a socket: a pipe that
//! holds at most one byte, whoever wakes it and however often.
//! `yebisu-et` sleeps the same way for the same reason.
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    io::{self, PipeReader, PipeWriter, Read, Write},
    os::fd::BorrowedFd,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub(super) struct Wake {
    /// Both ends live as long as the wake, so neither ever sees the end.
    reader: PipeReader,
    writer: PipeWriter,
    /// A byte is in the pipe, or about to be.
    waking: AtomicBool,
}

/// What ended a wait. Neither: the timeout, or a signal handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Ready {
    /// The socket has bytes, its end, or an error to read.
    pub(super) socket: bool,
    pub(super) woken: bool,
}

impl Wake {
    pub(super) fn new() -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        Ok(Self {
            reader,
            writer,
            waking: AtomicBool::new(false),
        })
    }

    /// Ends the wait that runs, or the next one. Call it after what the
    /// sleeper should see is in place. Never waits: the pipe is empty or
    /// holds one byte.
    pub(super) fn wake(&self) {
        if !self.waking.swap(true, Ordering::AcqRel)
            && let Err(error) = (&self.writer).write_all(&[1])
        {
            // The sleeper's own timeout is what is left.
            self.waking.store(false, Ordering::Release);
            tracing::warn!(%error, "Herdr 2 stream wake");
        }
    }

    /// Sleeps until the socket is readable, a wake, or `timeout`.
    pub(super) fn wait(&self, socket: BorrowedFd<'_>, timeout: Duration) -> io::Result<Ready> {
        let timeout = Timespec::try_from(timeout).map_err(io::Error::other)?;
        let mut fds = [
            PollFd::from_borrowed_fd(socket, PollFlags::IN),
            PollFd::new(&self.reader, PollFlags::IN),
        ];
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => return Ok(Ready::default()),
            Err(error) => return Err(error.into()),
        }
        let [socket, pipe] = &fds;
        // A hang-up or an error is read as such, so any event counts.
        let ready = Ready {
            socket: !socket.revents().is_empty(),
            woken: !pipe.revents().is_empty(),
        };
        if ready.woken {
            // The byte first, then the flag: whoever finds the flag still up
            // filled its queue before this point, and the caller looks at the
            // queues next.
            (&self.reader).read_exact(&mut [0])?;
            self.waking.swap(false, Ordering::AcqRel);
        }
        Ok(ready)
    }
}
