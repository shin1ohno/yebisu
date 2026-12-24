//! A launch that ended before it was stable (herdr-app#1683, #2123). Content
//! that crashes or freezes the app would do it again at every launch, because
//! the launch opens it again. A mark is on disk from before the restore until
//! the app has run undisturbed for [`SETTLED`] or was left the normal way. A
//! launch that finds the mark opens nothing by itself: the saved terminal
//! waits for Reconnect, and Hosts and Settings work.
use super::store::Writer;
use std::time::{Duration, Instant};

/// How long the same connections must be shown before a launch counts as
/// stable: longer than a dial and the first frames.
pub(super) const SETTLED: Duration = Duration::from_secs(30);

/// What is connected; a change starts the wait again, so content that has
/// just arrived gets its own [`SETTLED`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) connected: bool,
    pub(super) hidden: usize,
}

/// The mark is not kept by default (host tests, QA fixtures).
#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// This launch found the mark of the one before.
    unfinished: bool,
    /// The mark is on disk.
    marked: bool,
    /// The mark was taken away because the app was left, before it settled.
    left: bool,
    since: Option<(Instant, Shown)>,
}

impl Guard {
    /// The launch wrote its mark; `unfinished` when there was one already.
    pub(super) fn started(unfinished: bool) -> Self {
        Self {
            unfinished,
            marked: true,
            ..Self::default()
        }
    }

    /// Nothing is dialed that the user did not ask for.
    pub(crate) fn holds(&self) -> bool {
        self.unfinished
    }

    /// Every poll. A held launch settles only with a terminal connected:
    /// before that, nothing was tried.
    pub(super) fn poll(&mut self, now: Instant, shown: Shown, writer: Option<&Writer>) {
        if !self.marked && !self.left {
            return;
        }
        match self.since {
            Some((since, before)) if before == shown => {
                let tried = !self.unfinished || shown.connected;
                if tried && now.saturating_duration_since(since) >= SETTLED {
                    self.settle(writer);
                }
            }
            _ => self.since = Some((now, shown)),
        }
    }

    fn settle(&mut self, writer: Option<&Writer>) {
        self.write(false, writer);
        *self = Self::default();
    }

    /// The app is inactive or in the background: ending it now is no crash.
    pub(super) fn leave(&mut self, connected: bool, writer: Option<&Writer>) {
        if self.marked && (connected || !self.unfinished) {
            self.write(false, writer);
            self.left = true;
            self.unfinished = false;
        }
    }

    /// The app is active again before it settled.
    pub(super) fn back(&mut self, writer: Option<&Writer>) {
        if std::mem::take(&mut self.left) {
            self.since = None;
            self.write(true, writer);
        }
    }

    fn write(&mut self, mark: bool, writer: Option<&Writer>) {
        self.marked = mark;
        if let Some(writer) = writer {
            writer.mark(mark);
        }
    }
}
