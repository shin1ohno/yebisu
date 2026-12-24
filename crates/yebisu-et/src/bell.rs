//! What ends an [`EtStream`](crate::stream::EtStream) read that finds no
//! output: output, a nudge from the reader's own side, or the longest wait.
//!
//! Core has one thread for both directions: it writes what is queued, then
//! blocks in a read (F:sheprd-core-client/src/connection.rs:401-419), so what
//! is queued during a read waits until that read returns. A nudge returns it.
//! A stream whose caller has never nudged keeps the short wait, and so does
//! every stream while a caller that cannot nudge holds it lively.
//!
//! The flags have a lock of their own, held for a few instructions, so a
//! nudge never waits for the session, which may be opening a large catchup.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Flags {
    /// The session got output, or ended, since the reader last looked.
    ready: bool,
    /// The current read, or the next one, is to return without output.
    nudged: bool,
    /// The caller has nudged, so it does not rely on short waits.
    nudges: bool,
    /// Callers that hold the stream lively.
    lively: usize,
}

/// How a wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rung {
    /// The session has something for the reader.
    Ready,
    /// The read returns without output.
    Quiet,
}

pub(crate) struct Bell {
    flags: Mutex<Flags>,
    rung: Condvar,
    poll: Duration,
    idle: Duration,
}

impl Bell {
    /// Waits last `idle`, or `poll` while the caller cannot be relied on to
    /// nudge.
    pub(crate) fn new(poll: Duration, idle: Duration) -> Self {
        Self {
            flags: Mutex::default(),
            rung: Condvar::new(),
            poll,
            idle,
        }
    }

    /// Flags stay valid whatever thread died with them.
    fn flags(&self) -> MutexGuard<'_, Flags> {
        self.flags.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The caller queued something for the reader's thread.
    pub(crate) fn nudge(&self) {
        let mut flags = self.flags();
        flags.nudges = true;
        flags.nudged = true;
        self.rung.notify_all();
    }

    /// As a nudge, but from this crate: it says nothing about the caller.
    pub(crate) fn return_once(&self) {
        self.flags().nudged = true;
        self.rung.notify_all();
    }

    /// The session has output, or ended.
    pub(crate) fn ready(&self) {
        if !std::mem::replace(&mut self.flags().ready, true) {
            self.rung.notify_all();
        }
    }

    /// Before the reader looks at the session, so that what changes after
    /// its look is not missed.
    pub(crate) fn looking(&self) {
        self.flags().ready = false;
    }

    /// The read returns output, which answers a nudge as well.
    pub(crate) fn answered(&self) {
        self.flags().nudged = false;
    }

    pub(crate) fn hold(&self) {
        self.flags().lively += 1;
        // A long wait in progress becomes a short one.
        self.rung.notify_all();
    }

    pub(crate) fn release(&self) {
        let mut flags = self.flags();
        flags.lively = flags.lively.saturating_sub(1);
    }

    /// Waits for a read that began at `since`.
    pub(crate) fn wait(&self, since: Instant) -> Rung {
        let mut flags = self.flags();
        loop {
            if flags.ready {
                return Rung::Ready;
            }
            if std::mem::take(&mut flags.nudged) {
                return Rung::Quiet;
            }
            let longest = if flags.nudges && flags.lively == 0 {
                self.idle
            } else {
                self.poll
            };
            let left = longest.saturating_sub(since.elapsed());
            if left.is_zero() {
                return Rung::Quiet;
            }
            (flags, _) = self
                .rung
                .wait_timeout(flags, left)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}
