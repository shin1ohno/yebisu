//! What goes: recordings whose time is over, those there is no room for, and
//! those the owner wants forgotten.

use super::{Store, disk, lock, meta};
use crate::{
    Error, Result,
    config::Config,
    journal::{Expired, Fact},
};
use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    sync::{Change, FileInfo, FileName},
};

const DAY: u64 = 86_400_000;
/// A file takes whole blocks of the disk.
const CLUSTER: u64 = 4 << 10;

/// About how much of the disk a file takes, sealed.
pub(super) fn size(file: &FileInfo) -> u64 {
    let sealed = file.len + 54 + 16 * file.len.div_ceil(64 << 10).max(1);
    sealed.next_multiple_of(CLUSTER)
}

impl Store {
    /// Removes what the settings do not keep any longer. Of a terminal that has
    /// not ended the newest segment stays: it is what the terminal shows now.
    pub fn keep(&self, config: &Config) -> Result<()> {
        let now = self.cx.now();
        let mut files: Vec<FileInfo> = self.cx.catalog().listing().files().cloned().collect();
        files.sort_by_key(|file| file.to);
        let newest = self.newest_of_running(&files);
        files.retain(|file| match file.name {
            FileName::Segment { uid, index } => newest.get(&uid) != Some(&index),
            FileName::Index { .. } => true,
        });
        let days = |days: u32| Moment(now.0.saturating_sub(u64::from(days) * DAY));
        let (replay_from, text_from) = (days(config.replay_days), days(config.text_days));
        let is_text = |file: &FileInfo| matches!(file.name, FileName::Index { .. });
        let (old, mut left): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| {
            file.to
                < if is_text(file) {
                    text_from
                } else {
                    replay_from
                }
        });
        self.expire(&old, false)?;
        let mut over = self.stored_bytes().saturating_sub(config.max_bytes());
        // Stable, so each kind stays in the order of time.
        left.sort_by_key(is_text);
        let too_much = left.iter().take_while(|file| {
            let goes = over > 0;
            over = over.saturating_sub(size(file));
            goes
        });
        let too_much: Vec<FileInfo> = too_much.cloned().collect();
        self.expire(&too_much, true)?;
        self.cx.catalog().shorten()
    }

    /// The last segment of each terminal that may go on.
    fn newest_of_running(&self, files: &[FileInfo]) -> BTreeMap<TerminalUid, u32> {
        let mut newest = BTreeMap::new();
        for file in files {
            if let FileName::Segment { uid, index } = file.name {
                let last = newest.entry(uid).or_insert(index);
                *last = index.max(*last);
            }
        }
        newest.retain(|uid, _| {
            let open = lock(&self.tapes).contains_key(uid);
            open || self
                .load_meta(*uid)
                .is_some_and(|meta| !meta.ended && !meta.lost)
        });
        newest
    }

    /// Removes files, the oldest first, and says so in the journal.
    fn expire(&self, files: &[FileInfo], full: bool) -> Result<()> {
        let mut below: BTreeMap<TerminalUid, u32> = BTreeMap::new();
        for file in files {
            if let FileName::Segment { uid, index } = file.name {
                let until = below.entry(uid).or_insert(0);
                *until = (index + 1).max(*until);
            }
        }
        for (uid, below) in below {
            self.expire_segments(uid, below)?;
        }
        for file in files {
            if let FileName::Index { id } = file.name {
                self.texts().remove(id)?;
            }
        }
        for what in [Expired::Replay, Expired::Text] {
            let is_text = what == Expired::Text;
            let those = files
                .iter()
                .filter(|file| matches!(file.name, FileName::Index { .. }) == is_text);
            let until = those.clone().map(|file| file.to).max();
            if let Some(until) = until {
                self.cx.note(Fact::Expired {
                    what,
                    files: those.clone().count() as u64,
                    bytes: those.map(size).sum(),
                    until,
                    full,
                });
            }
        }
        Ok(())
    }

    /// Removes the segments of a terminal below a number.
    fn expire_segments(&self, uid: TerminalUid, below: u32) -> Result<()> {
        const WHAT: &str = "segments whose time is over";
        let folder = self.cx.root.terminal(uid);
        // The record first: what is missing below this was not lost.
        let open = lock(&self.tapes).get(&uid).cloned();
        let ended = match open {
            Some(tape) => {
                lock(&tape).keep_from(&self.cx, below)?;
                false
            }
            None => {
                let Some(key) = meta::load_key(&folder, self.cx.root.key(), uid)? else {
                    return Ok(());
                };
                let mut meta = super::Meta::load(&folder, &key, uid)?;
                meta.kept_from = below.max(meta.kept_from);
                meta.save(&*self.cx.disk, &folder, &key, uid)?;
                meta.ended || meta.lost
            }
        };
        let mut gone = Vec::new();
        let mut left = 0;
        for index in meta::segments(&folder).map_err(Error::io(WHAT))? {
            if index < below {
                disk::remove(&folder.join(meta::segment_name(index))).map_err(Error::io(WHAT))?;
                gone.push(Change::Gone(FileName::Segment { uid, index }));
            } else {
                left += 1;
            }
        }
        self.cx.catalog().change(gone);
        if ended && left == 0 {
            remove_folder(&folder).map_err(Error::io(WHAT))?;
        }
        Ok(())
    }

    /// Destroys everything there is of a terminal: first its key, so that from
    /// then on nothing of it can be read, then its files and its text. It is
    /// not recorded again. Doing it twice does no more; false says so.
    pub fn forget(&self, uid: TerminalUid) -> Result<bool> {
        const WHAT: &str = "a forgotten recording";
        let folder = self.cx.root.terminal(uid);
        // First, so that a tape that appears from here on is not written on.
        let known = !lock(&self.forgotten).insert(uid);
        let open = lock(&self.tapes).get(&uid).cloned();
        if !known && open.is_none() && !folder.exists() && !self.has_text(uid)? {
            lock(&self.forgotten).remove(&uid);
            return Err(super::no_such_terminal());
        }
        if let Some(tape) = open {
            lock(&tape).forget(&self.cx);
        }
        let there = folder.exists();
        if there {
            meta::destroy_key(&folder).map_err(Error::io(WHAT))?;
        }
        if !known {
            self.cx.note(Fact::Forgotten { uid });
        }
        if there {
            remove_folder(&folder).map_err(Error::io(WHAT))?;
        }
        let text = self.forget_text(uid)?;
        if there || !known {
            self.cx.catalog().change([Change::Forgotten(uid)]);
        }
        Ok(there || text || !known)
    }
}

/// Removes a terminal's folder with everything in it.
fn remove_folder(folder: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => disk::sync_folder_of(folder),
    }
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;
