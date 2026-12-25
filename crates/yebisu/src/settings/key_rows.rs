//! The key bar's file, `yebisu-key-rows.json`, written by the settings-store
//! thread. It is a file of its own because `yebisu-settings.json` is refused
//! above 4096 bytes, by older builds too, and then saves nothing at all.
//!
//! A file that this build cannot read, a later build's included, stays as it
//! is on disk: the default keys show, and only Reset replaces it, which keeps
//! it beside the new one.
use super::{SaveStatus, worker::Request};
use crate::{Error, Result};
use std::{
    fs,
    io::Read as _,
    path::Path,
    sync::{Arc, mpsc},
};
use yebisu_parity::key_rows::{Applied, Edit, KeyRows, decode, encode};

pub(super) const FILE: &str = "yebisu-key-rows.json";
pub(super) const PENDING: &str = "yebisu-key-rows.pending";
/// `decode` refuses a file of this many bytes, so no more is ever read.
const READ_BYTES: u64 = 256 * 1024 + 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// An edit now could be lost to the load, so none is taken.
    #[default]
    Loading,
    Ready,
    /// The file on disk could not be read and must stay.
    Refused,
}

/// The key bar and its save state, on the UI thread.
#[derive(Debug, Default)]
pub(crate) struct Owner {
    rows: Arc<KeyRows>,
    state: State,
    revision: u64,
    saved: u64,
    in_flight: Option<u64>,
    /// The last write failed; Retry, an edit or a return to the app clears it.
    write_failed: bool,
    error: Option<String>,
    /// The next write is the Reset of a refused file, which goes aside first.
    replaces: bool,
}

impl Owner {
    pub(crate) fn rows(&self) -> &Arc<KeyRows> {
        &self.rows
    }

    pub(crate) fn can_edit(&self) -> bool {
        self.state == State::Ready
    }

    /// Why the file on disk was refused; it stays there until Reset.
    pub(crate) fn refused(&self) -> Option<&str> {
        self.error
            .as_deref()
            .filter(|_| self.state == State::Refused)
    }

    pub(crate) fn apply(&mut self, edit: Edit) -> yebisu_parity::Result<Applied> {
        if !self.can_edit() {
            return Err(yebisu_parity::Error::NotReady("the key bar"));
        }
        let mut rows = KeyRows::clone(&self.rows);
        let applied = rows.apply(edit)?;
        if applied != Applied::Nothing {
            self.changed(rows);
        }
        Ok(applied)
    }

    /// The explicit Reset of a file that was refused: today's keys replace it.
    pub(crate) fn replace_refused(&mut self) {
        if self.state == State::Refused {
            self.state = State::Ready;
            self.error = None;
            self.replaces = true;
            self.changed(KeyRows::default());
        }
    }

    fn changed(&mut self, rows: KeyRows) {
        self.rows = Arc::new(rows);
        self.revision += 1;
        self.write_failed = false;
    }

    pub(super) fn loaded(&mut self, result: Result<Arc<KeyRows>>) {
        match result {
            Ok(rows) => {
                self.rows = rows;
                self.state = State::Ready;
            }
            Err(error) => {
                self.state = State::Refused;
                self.error = Some(format!("Key bar: {error}"));
            }
        }
    }

    pub(super) fn completed(&mut self, revision: u64, result: Result<()>) {
        if self.in_flight != Some(revision) {
            return;
        }
        self.in_flight = None;
        match result {
            Ok(()) => {
                self.saved = revision;
                self.error = None;
                self.replaces = false;
            }
            Err(error) => {
                self.error = Some(format!("Key bar: {error}"));
                // A newer edit is tried at once.
                self.write_failed = revision == self.revision;
            }
        }
    }

    /// Nothing is on its way to the disk and nothing waits to go.
    pub(super) fn idle(&self) -> bool {
        self.in_flight.is_none() && !self.pending()
    }

    fn pending(&self) -> bool {
        self.state == State::Ready && self.saved != self.revision && !self.write_failed
    }

    pub(super) fn retry(&mut self) {
        self.write_failed = false;
    }

    /// Sends the newest state to the thread; a full queue is tried again on
    /// the next poll.
    pub(super) fn flush(&mut self, sender: &mpsc::SyncSender<Request>) {
        if self.in_flight.is_some() || !self.pending() {
            return;
        }
        match sender.try_send(Request::SaveKeyRows {
            revision: self.revision,
            rows: self.rows.clone(),
            replaces: self.replaces,
        }) {
            Ok(()) => self.in_flight = Some(self.revision),
            Err(mpsc::TrySendError::Full(_)) => {}
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.error = Some("Key bar: settings worker disconnected".into());
                self.write_failed = true;
            }
        }
    }

    /// The sheet's state line for this file; `None` when it adds nothing.
    pub(super) fn save_status(&self) -> Option<SaveStatus> {
        match &self.error {
            Some(reason) => Some(SaveStatus::Failed {
                reason: reason.clone(),
                retry: self.state != State::Refused,
            }),
            None => (!self.idle()).then_some(SaveStatus::Saving),
        }
    }
}

pub(super) fn load(root: &Path) -> Result<KeyRows> {
    let file = match fs::File::open(root.join(FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(KeyRows::default());
        }
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(READ_BYTES).read_to_end(&mut bytes)?;
    decode(&bytes).map_err(refused)
}

/// Writes `rows`. A file that they replace unread goes aside first: with no
/// copy of it nothing is written.
pub(super) fn save(root: &Path, rows: &KeyRows, replaces: bool) -> Result<()> {
    let bytes = encode(rows).map_err(refused)?;
    if replaces
        && let Err(error) = crate::persist::set_aside(&root.join(FILE))
        // An earlier try moved it, and only its write failed.
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(error.into());
    }
    Ok(crate::persist::write_atomic(root, FILE, PENDING, &bytes)?)
}

/// The crate's errors have no text from the file.
fn refused(error: yebisu_parity::Error) -> Error {
    Error::Settings(error.to_string())
}

#[cfg(test)]
#[path = "key_rows_tests.rs"]
mod tests;
