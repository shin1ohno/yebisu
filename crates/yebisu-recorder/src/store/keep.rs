//! What goes because its time is over, or because there is no room for it. What
//! is wrong with one terminal keeps none of the others: the limits have to hold.

use super::{Error, Store, Trouble, aside, disk, live, lock, meta};
use crate::{
    Result,
    config::Config,
    journal::{Expired, Fact},
};
use std::{
    collections::{BTreeMap, HashSet},
    io::ErrorKind,
};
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

fn is_text(file: &FileInfo) -> bool {
    matches!(file.name, FileName::Index { .. })
}

/// The segments whose text is in an index file.
type Covered = HashSet<(TerminalUid, u32)>;

fn is_unread(file: &FileInfo, covered: &Covered) -> bool {
    matches!(file.name, FileName::Segment { uid, index } if !covered.contains(&(uid, index)))
}

impl Store {
    /// Removes what the settings do not keep any longer. Of a terminal that has
    /// not ended the newest segment stays: it is what the terminal shows now. A
    /// segment whose text is not in the index yet stays as long as text does.
    pub fn keep(&self, config: &Config) -> Result<()> {
        let mut trouble = Trouble::default();
        // By a clock that is wrong everything can look old.
        let by_age = self.look_at_clock();
        let now = self.cx.now();
        let days = |days: u32| Moment(now.0.saturating_sub(u64::from(days) * DAY));
        let (replay_from, text_from) = (days(config.replay_days), days(config.text_days));
        let mut files: Vec<FileInfo> = self.cx.catalog().listing().files().cloned().collect();
        files.sort_by_key(|file| file.to);
        let newest = self.newest_of_running(&files);
        files.retain(|file| match file.name {
            FileName::Segment { uid, index } => newest.get(&uid) != Some(&index),
            FileName::Index { .. } => true,
        });
        let covered = self.covered()?;
        let (has_sink, unreadable) = {
            let text = lock(&self.text);
            (text.has_sink(), text.unreadable.clone())
        };
        let waits = |file: &FileInfo| {
            // Of what does not read there is no text to wait for.
            has_sink && is_unread(file, &covered) && is_unread(file, &unreadable)
        };
        let is_old = |file: &FileInfo| {
            let keeps_to = if is_text(file) || waits(file) {
                text_from
            } else {
                replay_from
            };
            by_age && file.to < keeps_to
        };
        // A terminal's segments go in the order of their numbers, or not at all.
        let mut stays: BTreeMap<TerminalUid, u32> = BTreeMap::new();
        for file in files.iter().filter(|file| !is_old(file)) {
            if let FileName::Segment { uid, index } = file.name {
                let first = stays.entry(uid).or_insert(index);
                *first = index.min(*first);
            }
        }
        let is_behind = |file: &FileInfo| {
            matches!(file.name, FileName::Segment { uid, index }
                if stays.get(&uid).is_some_and(|first| index > *first))
        };
        let (old, mut left): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| is_old(file) && !is_behind(file));
        trouble.note(self.expire(&old, false, &covered));
        let mut asides = aside::all(&self.cx.root)?;
        if by_age {
            let (old, rest) = asides
                .into_iter()
                .partition::<Vec<_>, _>(|aside| aside.at < replay_from);
            for aside in old {
                trouble.note(aside.remove());
            }
            asides = rest;
        }

        let mut over = self.stored_bytes().saturating_sub(config.max_bytes());
        // Nobody can read these, so they go first.
        for aside in asides {
            if over == 0 {
                break;
            }
            let size = aside.size();
            if trouble.note(aside.remove()).is_some() {
                over = over.saturating_sub(size);
            }
        }
        // Stable, so each kind stays in the order of time.
        left.sort_by_key(is_text);
        let too_much = left.iter().take_while(|file| {
            let goes = over > 0;
            over = over.saturating_sub(size(file));
            goes
        });
        let too_much: Vec<FileInfo> = too_much.cloned().collect();
        trouble.note(self.expire(&too_much, true, &covered));
        trouble.note(self.cx.catalog().shorten());
        trouble.over(())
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

    /// Removes files, the oldest first, and says in the journal which went.
    fn expire(&self, files: &[FileInfo], full: bool, covered: &Covered) -> Result<()> {
        let mut trouble = Trouble::default();
        let mut below: BTreeMap<TerminalUid, u32> = BTreeMap::new();
        for file in files {
            if let FileName::Segment { uid, index } = file.name {
                let until = below.entry(uid).or_insert(0);
                *until = (index + 1).max(*until);
            }
        }
        for (uid, below) in below {
            trouble.note(self.expire_segments(uid, below));
        }
        for file in files {
            if let FileName::Index { id } = file.name {
                trouble.note(self.texts().remove(id));
            }
        }
        let gone: Vec<&FileInfo> = {
            let catalog = self.cx.catalog();
            let gone = |file: &&FileInfo| !catalog.listing().has(&file.name);
            files.iter().filter(gone).collect()
        };
        for what in [Expired::Replay, Expired::Text] {
            let those = || {
                let those = gone.iter().copied();
                those.filter(|file| is_text(file) == (what == Expired::Text))
            };
            if let Some(until) = those().map(|file| file.to).max() {
                self.cx.note(Fact::Expired {
                    what,
                    files: those().count() as u64,
                    bytes: those().map(size).sum(),
                    until,
                    full,
                    unread: those().filter(|file| is_unread(file, covered)).count() as u64,
                });
            }
        }
        trouble.over(())
    }

    /// Removes the segments of a terminal below a number.
    fn expire_segments(&self, uid: TerminalUid, below: u32) -> Result<()> {
        const WHAT: &str = "segments whose time is over";
        let folder = self.cx.root.terminal(uid);
        // The record first: what is missing below this was not lost.
        let (said, over) = self.keep_from(uid, below);
        match &said {
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::StorageFull => {}
            Err(_) => return said,
            Ok(()) => {}
        }
        let mut gone: Vec<Change> = {
            let catalog = self.cx.catalog();
            let listed = catalog.listing().files().map(|file| file.name.clone());
            let ours = listed.filter(
                |name| matches!(name, FileName::Segment { uid: of, index } if *of == uid && *index < below),
            );
            ours.map(Change::Gone).collect()
        };
        let mut trouble = Trouble::default();
        for change in &gone {
            if let Change::Gone(FileName::Segment { index, .. }) = change
                && !folder.join(meta::segment_name(*index)).exists()
            {
                self.cx.damaged(uid, Some(*index));
            }
        }
        let mut left = 0;
        for index in meta::segments(&folder).unwrap_or_default() {
            let removed = index < below && {
                let path = folder.join(meta::segment_name(index));
                trouble
                    .note(disk::remove(&path).map_err(Error::io(WHAT)))
                    .is_some()
            };
            if !removed {
                left += 1;
                let name = FileName::Segment { uid, index };
                gone.retain(|change| !matches!(change, Change::Gone(gone) if *gone == name));
            }
        }
        if said.is_err() {
            // There is room now.
            trouble.note(self.keep_from(uid, below).0);
        }
        let listed = self.cx.catalog().change(gone);
        // A folder that is missing from a list that still names its files looks
        // like a loss; the next start removes one that stays.
        if over && left == 0 && listed && !live::path(&folder).exists() {
            trouble.note(disk::remove_folder(&folder).map_err(Error::io(WHAT)));
        }
        trouble.over(())
    }

    /// Writes into a terminal's record that segments below a number went on
    /// purpose. Returns too whether nothing will follow the segments it has.
    fn keep_from(&self, uid: TerminalUid, below: u32) -> (Result<()>, bool) {
        let open = lock(&self.tapes).get(&uid).cloned();
        if let Some(tape) = open {
            return (lock(&tape).keep_from(&self.cx, below), false);
        }
        let folder = self.cx.root.terminal(uid);
        let read = meta::load_key(&folder, self.cx.root.key(), uid).and_then(|key| {
            let key = key.ok_or(Error::NoSuchTerminal)?;
            Ok((super::Meta::load(&folder, &key, uid)?, key))
        });
        match read {
            Ok((mut meta, key)) => {
                meta.kept_from = below.max(meta.kept_from);
                let saved = meta.save(&*self.cx.disk, &folder, &key, uid);
                (saved, meta.ended || meta.lost)
            }
            // The folder went, or is about to.
            Err(Error::NoSuchTerminal) => (Ok(()), false),
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {
                self.cx.damaged(uid, None);
                (Ok(()), true)
            }
            Err(Error::Recall(_)) => {
                self.cx.damaged(uid, None);
                (Ok(()), true)
            }
            Err(error) => (Err(error), false),
        }
    }
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;
