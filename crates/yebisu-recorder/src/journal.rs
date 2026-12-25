//! The recorder's own life, as lines of JSON: starts, stops, signs of life,
//! losses, deletions. It names terminals by their identity only and holds
//! nothing that a terminal showed.
//!
//! What a crash leaves out of it can be told from it: the time from the last sign
//! of life to the next start is a gap in every recording that goes on.

use crate::{
    Error, Result,
    store::disk::{self, Disk},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};
use yebisu_recall::model::{Gap, GapCause, Moment, TerminalUid};

/// Bytes of the file. One is written every 30 seconds and a few for each loss,
/// and signs of life that others follow are removed.
const MAX_FILE: u64 = 256 << 20;
/// Signs of life after which the file is written anew without them.
const MANY_BEATS: usize = 3_000;
/// Lines that wait for a disk that takes nothing. The oldest go first: the
/// recordings themselves say what was lost.
const MAX_WAITING: usize = 10_000;

/// Something the recorder did or found out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fact {
    Started {
        version: String,
    },
    /// Every event up to `whole` is safe on the disk, in every terminal.
    Alive {
        whole: Moment,
    },
    /// Nothing was listened to from this moment on.
    Stopped {
        whole: Moment,
    },
    /// The host slept.
    Slept {
        from: Moment,
        to: Moment,
    },
    /// A recording says that something may be missing.
    Loss {
        uid: TerminalUid,
        gap: Gap,
    },
    Paused {
        uid: TerminalUid,
    },
    Resumed {
        uid: TerminalUid,
    },
    /// The owner forgot a terminal. This is all that is left of it.
    Forgotten {
        uid: TerminalUid,
    },
    /// Files whose time was over, or for which there was no room.
    Expired {
        what: Expired,
        files: u64,
        bytes: u64,
        /// The end of the newest of them.
        until: Moment,
        /// Because of the size limit, not of their age.
        full: bool,
    },
    /// A file that does not read; `None` is the terminal's record.
    Damaged {
        uid: TerminalUid,
        index: Option<u32>,
    },
    /// The disk refuses to take anything, or takes it again.
    Storage {
        works: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expired {
    Replay,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub at: Moment,
    pub fact: Fact,
}

/// A time in which nothing was recorded, whatever ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outage {
    pub from: Moment,
    pub to: Moment,
    /// The host slept, so nothing ran either.
    pub slept: bool,
}

/// Reads what is whole. Lines of a newer version, and one that a crash cut, are
/// left out.
pub fn read(path: &Path) -> Result<Vec<Line>> {
    let bytes = disk::read(path, MAX_FILE).map_err(Error::io("the journal"))?;
    let bytes = bytes.unwrap_or_default();
    let lines = bytes.split_inclusive(|byte| *byte == b'\n');
    Ok(lines
        .filter(|line| line.ends_with(b"\n"))
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}

/// Until when the recorder last surely had everything.
pub fn whole_until(lines: &[Line]) -> Moment {
    let whole = lines.iter().rev().find_map(|line| match line.fact {
        Fact::Alive { whole } | Fact::Stopped { whole } => Some(whole),
        _ => None,
    });
    whole.unwrap_or_default()
}

/// Every time without a recorder, and every sleep, in order.
pub fn outages(lines: &[Line]) -> Vec<Outage> {
    let mut found = Vec::new();
    let mut whole: Option<Moment> = None;
    for line in lines {
        match line.fact {
            Fact::Started { .. } => {
                // One that was killed before its first sign of life knew
                // nothing for sure but its start.
                if let Some(from) = whole {
                    found.push(Outage {
                        from,
                        to: line.at,
                        slept: false,
                    });
                }
                whole = whole.or(Some(line.at));
            }
            Fact::Alive { whole: until } | Fact::Stopped { whole: until } => whole = Some(until),
            Fact::Slept { from, to } => found.push(Outage {
                from,
                to,
                slept: true,
            }),
            _ => {}
        }
    }
    found
}

/// Losses since `since`: when they were noted, whose they are, and what.
pub fn losses(lines: &[Line], since: Moment) -> impl Iterator<Item = (Moment, TerminalUid, Gap)> {
    lines.iter().filter_map(move |line| match line.fact {
        // That a terminal ran before anything recorded it is no loss of ours.
        Fact::Loss { uid, gap } if line.at >= since && gap.cause != GapCause::BeforeRecording => {
            Some((line.at, uid, gap))
        }
        _ => None,
    })
}

pub fn forgotten(lines: &[Line]) -> HashSet<TerminalUid> {
    let uids = lines.iter().filter_map(|line| match line.fact {
        Fact::Forgotten { uid } => Some(uid),
        _ => None,
    });
    uids.collect()
}

/// The journal of a running recorder, the only one that writes it.
pub(crate) struct Journal {
    path: PathBuf,
    disk: Arc<dyn Disk>,
    file: Option<File>,
    /// Bytes of the file that are whole lines.
    len: u64,
    beats: usize,
    waiting: VecDeque<Line>,
}

impl Journal {
    /// Opens it, and returns what is in it.
    pub fn open(path: PathBuf, disk: Arc<dyn Disk>) -> Result<(Self, Vec<Line>)> {
        let lines = read(&path)?;
        let mut journal = Self {
            path,
            disk,
            file: None,
            len: 0,
            beats: 0,
            waiting: VecDeque::new(),
        };
        journal.reopen().map_err(Error::io("the journal"))?;
        Ok((journal, lines))
    }

    /// Opens the file, and cuts off a line that a crash or an error left half
    /// written.
    fn reopen(&mut self) -> std::io::Result<()> {
        let file = disk::open_append(&self.path)?;
        let bytes = disk::read(&self.path, MAX_FILE)?.unwrap_or_default();
        let whole = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        file.set_len(whole as u64)?;
        self.len = whole as u64;
        self.file = Some(file);
        Ok(())
    }

    /// Adds a line and makes it last. While the disk refuses, the line waits for
    /// the next one.
    pub fn add(&mut self, at: Moment, fact: Fact) -> bool {
        self.beats += usize::from(matches!(fact, Fact::Alive { .. }));
        if self.waiting.len() >= MAX_WAITING {
            self.waiting.pop_front();
        }
        self.waiting.push_back(Line { at, fact });
        let written = self.write().is_ok();
        if written && self.beats > MANY_BEATS {
            // A file that stays long is no harm.
            let _ = self.shorten();
            self.beats = 0;
        }
        written
    }

    fn write(&mut self) -> std::io::Result<()> {
        if self.file.is_none() {
            self.reopen()?;
        }
        let Some(file) = &self.file else {
            return Ok(());
        };
        let mut bytes = Vec::new();
        for line in &self.waiting {
            serde_json::to_writer(&mut bytes, line)?;
            bytes.push(b'\n');
        }
        let done = self
            .disk
            .write(file, &bytes)
            .and_then(|()| self.disk.sync(file));
        if done.is_ok() {
            self.len += bytes.len() as u64;
            self.waiting.clear();
        } else {
            // Half a line would spoil the next one.
            self.file = None;
        }
        done
    }

    /// Writes the file anew without the signs of life that others follow.
    fn shorten(&mut self) -> Result<()> {
        let lines = read(&self.path)?;
        let mut bytes = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            let next = lines.get(at + 1).map(|next| &next.fact);
            let beat = |fact: &Fact| matches!(fact, Fact::Alive { .. });
            if beat(&line.fact) && next.is_some_and(beat) {
                continue;
            }
            serde_json::to_writer(&mut bytes, line)
                .map_err(|error| Error::io("the journal")(error.into()))?;
            bytes.push(b'\n');
        }
        disk::replace(&*self.disk, &self.path, &bytes).map_err(Error::io("the journal"))?;
        self.reopen().map_err(Error::io("the journal"))
    }
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
