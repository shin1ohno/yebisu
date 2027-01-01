//! How far each record file was read, in a small file of our own.
//!
//! The file is a log: one JSON line per cursor that moved, the last one for a
//! file counts. A pass over a busy host moves a few cursors out of thousands,
//! so only those are written. It is written anew when most of it is stale.
//!
//! Files are known by a digest: their paths can hold what must not be stored.

use super::{
    Agent, Result,
    carry::Carry,
    error::{Error, io},
    find::Mark,
    proof::Position,
};
use crate::store::disk::sync_folder_of;
use rustix::fs::FlockOperation;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use yebisu_recall::model::TerminalUid;

/// Bytes of one cursor's line. Every text and every list in one is limited, to
/// less than half of this together.
pub(super) const MAX_LINE: u64 = 1 << 20;
/// Stale bytes that are not worth writing the file anew.
const SLACK: u64 = 4 << 20;
/// Walks that must miss a file before it counts as gone: Codex replaces a
/// file while it compresses it.
const MISSES: u8 = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Cursor {
    pub agent: Agent,
    pub uid: Option<TerminalUid>,
    /// The file as it was when it was read to its end, or as it was but
    /// unfinished, or nothing.
    pub seen: Mark,
    pub at: Position,
    /// Read to the end but for a last line without an end, whose writer may
    /// still be at it.
    pub waiting: bool,
    /// The receiver knows that what follows cannot be read.
    pub told_unread: bool,
    /// Grows when the file is not a continuation of what was read.
    pub generation: u32,
    pub carry: Carry,
    #[serde(skip)]
    pub missed: u8,
}

impl Cursor {
    /// Nothing of the file is left to read, as long as it does not change.
    fn is_read(&self) -> bool {
        !self.waiting && !self.seen.is_unfinished()
    }
}

/// What is left of a cursor whose file is gone, or must not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Rest {
    /// The agent removed the file. If it comes back with this size, it is old.
    /// The owner can still say to forget it.
    Gone { size: u64, uid: Option<TerminalUid> },
    /// The owner forgot this record: it is never read again.
    Forgotten,
}

#[derive(Serialize, Deserialize)]
enum Entry<C> {
    At(u64, C),
    Rest(u64, Rest),
    /// Forgotten without being known: only its identity is there to go by.
    Barred(TerminalUid),
}

pub(super) struct State {
    path: PathBuf,
    log: File,
    /// Locked while this state is in use. Two importers would each write the
    /// file from their own memory, and one could undo what the other forgot.
    _lock: File,
    cursors: HashMap<u64, Cursor>,
    rest: HashMap<u64, Rest>,
    barred: HashSet<TerminalUid>,
    /// Bytes of the log, and of what it was after it was last written anew.
    size: u64,
    fresh: u64,
}

impl State {
    pub(super) fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(io("make the directory of the import state"))?;
        }
        let lock = open_log(&path.with_extension("lock"))?;
        rustix::fs::flock(&lock, FlockOperation::NonBlockingLockExclusive).map_err(|error| {
            if error == rustix::io::Errno::WOULDBLOCK {
                Error::Busy
            } else {
                io("lock the import state")(error.into())
            }
        })?;
        let log = open_log(path)?;
        sync_folder_of(path).map_err(io("sync the directory of the import state"))?;
        let mut state = Self {
            path: path.to_owned(),
            log,
            _lock: lock,
            cursors: HashMap::new(),
            rest: HashMap::new(),
            barred: HashSet::new(),
            size: 0,
            fresh: 0,
        };
        let is_whole = state.load()?;
        // A line that was cut off must not swallow the next one.
        if !is_whole || state.size > SLACK {
            state.rewrite()?;
        }
        state.fresh = state.size;
        Ok(state)
    }

    fn load(&mut self) -> Result<bool> {
        let mut log = BufReader::new(&self.log);
        let mut line = Vec::new();
        let mut is_whole = true;
        loop {
            line.clear();
            let got = (&mut log)
                .take(MAX_LINE)
                .read_until(b'\n', &mut line)
                .map_err(io("read the import state"))?;
            if got == 0 {
                return Ok(is_whole);
            }
            self.size += got as u64;
            // A damaged cursor costs reading its file again.
            match serde_json::from_slice(&line) {
                Ok(Entry::At(key, cursor)) => {
                    self.rest.remove(&key);
                    self.cursors.insert(key, cursor);
                }
                Ok(Entry::Rest(key, rest)) => {
                    self.cursors.remove(&key);
                    self.rest.insert(key, rest);
                }
                Ok(Entry::Barred(uid)) => {
                    self.barred.insert(uid);
                }
                Err(_) => is_whole = false,
            }
        }
    }

    pub(super) fn get(&self, key: u64) -> Option<&Cursor> {
        self.cursors.get(&key)
    }

    pub(super) fn rest(&self, key: u64) -> Option<Rest> {
        self.rest.get(&key).copied()
    }

    pub(super) fn is_barred(&self, uid: TerminalUid) -> bool {
        self.barred.contains(&uid)
    }

    pub(super) fn len(&self) -> usize {
        self.cursors.len()
    }

    /// Before a walk over an agent's files: each counts as missed until seen.
    pub(super) fn start_walk(&mut self, agent: Agent) {
        for cursor in self.cursors.values_mut() {
            if cursor.agent == agent {
                cursor.missed = cursor.missed.saturating_add(1);
            }
        }
    }

    pub(super) fn saw(&mut self, key: u64) {
        if let Some(cursor) = self.cursors.get_mut(&key) {
            cursor.missed = 0;
        }
    }

    /// After a walk. One that could not look everywhere proves nothing;
    /// after a whole one, the cursors of files that are gone shrink. Returns how
    /// many of those were not read to their end.
    pub(super) fn end_walk(&mut self, agent: Agent, partial: bool) -> Result<u64> {
        let mut gone = Vec::new();
        for (key, cursor) in &mut self.cursors {
            if cursor.agent != agent {
                continue;
            }
            if partial {
                cursor.missed = 0;
            } else if cursor.missed >= MISSES {
                gone.push(*key);
            }
        }
        let mut lost = 0;
        let mut lines = Vec::new();
        for key in gone {
            let Some(cursor) = self.cursors.remove(&key) else {
                continue;
            };
            let is_read = cursor.is_read();
            lost += u64::from(!is_read && !cursor.told_unread);
            let size = if is_read { cursor.seen.size } else { 0 };
            let uid = cursor.uid;
            let rest = Rest::Gone { size, uid };
            self.rest.insert(key, rest);
            write(&mut lines, &Entry::<()>::Rest(key, rest))?;
        }
        self.append(&lines)?;
        Ok(lost)
    }

    /// Makes moved cursors durable.
    pub(super) fn save(&mut self, moved: Vec<(u64, Cursor)>) -> Result<()> {
        let mut lines = Vec::new();
        for (key, cursor) in &moved {
            write(&mut lines, &Entry::At(*key, cursor))?;
        }
        self.append(&lines)?;
        for (key, cursor) in moved {
            self.rest.remove(&key);
            self.cursors.insert(key, cursor);
        }
        if self.size > self.fresh * 3 + SLACK {
            self.rewrite()?;
        }
        Ok(())
    }

    /// Leaves nothing of a record but that it must not be read again. False when
    /// it was not known; then its identity is remembered, for a file that comes.
    pub(super) fn forget(&mut self, uid: TerminalUid) -> Result<bool> {
        let read = self.cursors.iter().find(|(_, at)| at.uid == Some(uid));
        let gone = |rest: &Rest| matches!(rest, Rest::Gone { uid: Some(gone), .. } if *gone == uid);
        let known = read
            .map(|(key, _)| *key)
            .or_else(|| Some(*self.rest.iter().find(|(_, rest)| gone(rest))?.0));
        if let Some(key) = known {
            self.cursors.remove(&key);
            self.rest.insert(key, Rest::Forgotten);
        } else {
            self.barred.insert(uid);
        }
        // Its title is still in older lines of the log.
        self.rewrite()?;
        Ok(known.is_some())
    }

    /// The file of a barred record was found.
    pub(super) fn bar(&mut self, key: u64) -> Result<()> {
        let mut line = Vec::new();
        write(&mut line, &Entry::<()>::Rest(key, Rest::Forgotten))?;
        self.append(&line)?;
        self.cursors.remove(&key);
        self.rest.insert(key, Rest::Forgotten);
        Ok(())
    }

    fn append(&mut self, lines: &[u8]) -> Result<()> {
        if lines.is_empty() {
            return Ok(());
        }
        self.log
            .write_all(lines)
            .and_then(|()| self.log.sync_data())
            .map_err(io("write the import state"))?;
        self.size += lines.len() as u64;
        Ok(())
    }

    fn rewrite(&mut self) -> Result<()> {
        const WHAT: &str = "write the import state anew";
        let new = self.path.with_extension("new");
        match std::fs::remove_file(&new) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(io(WHAT)(error));
            }
            _ => {}
        }
        let mut lines = std::io::BufWriter::new(open_log(&new)?);
        for (key, cursor) in &self.cursors {
            write(&mut lines, &Entry::At(*key, cursor))?;
        }
        for (key, rest) in &self.rest {
            write(&mut lines, &Entry::<()>::Rest(*key, *rest))?;
        }
        for uid in &self.barred {
            write(&mut lines, &Entry::<()>::Barred(*uid))?;
        }
        let log = lines
            .into_inner()
            .map_err(|error| io(WHAT)(error.into_error()))?;
        log.sync_all().map_err(io(WHAT))?;
        let size = log.metadata().map_err(io(WHAT))?.len();
        std::fs::rename(&new, &self.path).map_err(io(WHAT))?;
        (self.log, self.size, self.fresh) = (log, size, size);
        // Until then a crash could bring back the old file, and what was forgotten.
        sync_folder_of(&self.path).map_err(io(WHAT))
    }
}

fn open_log(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed())
        .open(path)
        .map_err(io("open the import state"))
}

fn write<C: Serialize>(to: &mut impl Write, entry: &Entry<C>) -> Result<()> {
    serde_json::to_writer(&mut *to, entry).map_err(Error::State)?;
    to.write_all(b"\n").map_err(io("write the import state"))
}

#[cfg(test)]
#[path = "cursor_tests.rs"]
mod tests;
