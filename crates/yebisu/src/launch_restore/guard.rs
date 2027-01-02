//! A launch that ended before it was stable (herdr-app#1683, #2123). Content
//! that crashes or freezes the app would do it again at every launch, because
//! the launch opens it again. A mark is on disk from before the restore until
//! the app has run undisturbed for [`SETTLED`] or was left. A launch that
//! finds the mark opens nothing by itself: the saved terminal waits for
//! Reconnect, and Hosts and Settings work.
//!
//! An app that is left may be ended at any time without a word, so leaving
//! takes the mark away at once, also from a launch that opened nothing:
//! closing the app never costs a tap at the next start. A frozen app hears of
//! no phase and keeps its mark, and so does one ended while it is in front.
use super::store::{Hold, Writer};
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
                    self.write(false, writer, None);
                    *self = Self::default();
                }
            }
            _ => self.since = Some((now, shown)),
        }
    }

    /// The app is inactive, in the background or quits: ending it now is no
    /// crash. `hold` keeps it running until the mark is off the disk. A held
    /// launch that connected is held no more; any other opens nothing when
    /// the app comes back.
    pub(super) fn leave(
        &mut self,
        connected: bool,
        writer: Option<&Writer>,
        hold: impl FnOnce() -> Option<Hold>,
    ) {
        if self.marked {
            self.write(false, writer, hold());
            self.left = true;
            self.unfinished &= !connected;
        }
    }

    /// The app is active again before it settled.
    pub(super) fn back(&mut self, writer: Option<&Writer>) {
        if std::mem::take(&mut self.left) {
            self.since = None;
            self.write(true, writer, None);
        }
    }

    fn write(&mut self, mark: bool, writer: Option<&Writer>, hold: Option<Hold>) {
        self.marked = mark;
        if let Some(writer) = writer {
            writer.mark(mark, hold);
        }
    }
}
