//! The list of files that the iPad fetches, as a file of its own, `changes`: one
//! line of JSON for each file that came or went, numbered for ever. The number
//! is the cursor of a sync, so a sync goes on after any restart of either side.
//!
//! The files themselves are the truth. A start compares them with the list and
//! adds what a crash left out.

use super::disk::{self, Disk};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    sync::{Change, FileInfo, FileName, MAX_CHANGES, Tell},
};

/// A year of files, and those that went.
const MAX_FILE: u64 = 1 << 30;
/// How long an iPad may stay away and still learn what went. After that it is
/// told to compare everything.
const REMEMBER: u64 = 90 * 86_400_000;
/// Lines beyond those needed after which the file is written anew.
const SPARE: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Line {
    n: u64,
    at: Moment,
    change: Change,
}

/// The first line of a file that was written anew.
#[derive(Serialize, Deserialize)]
struct Floor {
    floor: u64,
}

/// The list as read from the file, for those who only read.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    /// Cursors below this may have missed a file that went.
    floor: u64,
    /// The number of the last change.
    last: u64,
    lines: Vec<Line>,
    /// Files that are there, by the number they came under.
    files: BTreeMap<FileName, u64>,
}

impl Listing {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = disk::read(path, MAX_FILE).map_err(Error::io("the list of files"))?;
        let mut listing = Self::default();
        for line in bytes
            .unwrap_or_default()
            .split_inclusive(|byte| *byte == b'\n')
        {
            if !line.ends_with(b"\n") {
                break;
            }
            if let Ok(line) = serde_json::from_slice::<Line>(line) {
                listing.take(line);
            } else if let Ok(Floor { floor }) = serde_json::from_slice(line) {
                listing.floor = floor;
                listing.last = listing.last.max(floor);
            }
        }
        Ok(listing)
    }

    fn take(&mut self, line: Line) {
        self.last = self.last.max(line.n);
        match &line.change {
            Change::Added(info) => {
                self.files.insert(info.name.clone(), line.n);
            }
            Change::Gone(name) => {
                self.files.remove(name);
            }
            Change::Forgotten(uid) => self.drop_terminal(*uid),
        }
        self.lines.push(line);
    }

    fn drop_terminal(&mut self, uid: TerminalUid) {
        self.files
            .retain(|name, _| !matches!(name, FileName::Segment { uid: of, .. } if *of == uid));
    }

    /// Whether a line still says something.
    fn counts(&self, line: &Line) -> bool {
        match &line.change {
            Change::Added(info) => self.files.get(&info.name) == Some(&line.n),
            Change::Gone(_) | Change::Forgotten(_) => true,
        }
    }

    /// The number of the next change.
    pub fn next_number(&self) -> u64 {
        self.last + 1
    }

    /// The files that are there, in the order they came.
    pub fn files(&self) -> impl Iterator<Item = &FileInfo> {
        self.lines.iter().filter_map(|line| match &line.change {
            Change::Added(info) if self.counts(line) => Some(info),
            _ => None,
        })
    }

    /// The answer to `Ask::List`.
    pub fn after(&self, cursor: Option<u64>) -> Tell {
        let known = cursor.filter(|cursor| (self.floor..=self.last).contains(cursor));
        let start = known.unwrap_or(0);
        let from = self.lines.partition_point(|line| line.n <= start);
        // One who starts from nothing has no use for what went.
        let news = self.lines[from..].iter().filter(|line| {
            self.counts(line) && (known.is_some() || matches!(line.change, Change::Added(_)))
        });
        let mut page: Vec<&Line> = news.take(MAX_CHANGES + 1).collect();
        let more = page.len() > MAX_CHANGES;
        page.truncate(MAX_CHANGES);
        let next = if more {
            page.last().map_or(start, |line| line.n)
        } else {
            self.last
        };
        Tell::Changes {
            changes: page.into_iter().map(|line| line.change.clone()).collect(),
            next,
            more,
            reset: cursor.is_some() && known.is_none(),
        }
    }
}

/// The list of a running recorder, the only one that writes it.
pub(crate) struct Catalog {
    path: PathBuf,
    disk: Arc<dyn Disk>,
    file: Option<File>,
    listing: Listing,
    /// Lines that the disk did not take yet.
    waiting: VecDeque<Line>,
    clock: crate::capture::Clock,
}

impl Catalog {
    pub fn open(path: PathBuf, disk: Arc<dyn Disk>, clock: crate::capture::Clock) -> Result<Self> {
        let listing = Listing::read(&path)?;
        let mut catalog = Self {
            path,
            disk,
            file: None,
            listing,
            waiting: VecDeque::new(),
            clock,
        };
        catalog.reopen().map_err(Error::io("the list of files"))?;
        Ok(catalog)
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    fn reopen(&mut self) -> io::Result<()> {
        let file = disk::open_append(&self.path)?;
        let bytes = disk::read(&self.path, MAX_FILE)?.unwrap_or_default();
        let whole = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        file.set_len(whole as u64)?;
        self.file = Some(file);
        Ok(())
    }

    pub fn added(&mut self, info: FileInfo) {
        self.change([Change::Added(info)]);
    }

    /// Adds changes. While the disk refuses they wait; a crash meanwhile costs
    /// nothing, for the next start finds the files.
    pub fn change(&mut self, changes: impl IntoIterator<Item = Change>) {
        let at = (self.clock)();
        for change in changes {
            let line = Line {
                n: self.listing.next_number(),
                at,
                change,
            };
            self.waiting.push_back(line.clone());
            self.listing.take(line);
        }
        if self.write().is_err() {
            self.file = None;
        }
    }

    fn write(&mut self) -> io::Result<()> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        if self.file.is_none() {
            self.reopen()?;
        }
        let mut bytes = Vec::new();
        for line in &self.waiting {
            serde_json::to_writer(&mut bytes, line)?;
            bytes.push(b'\n');
        }
        if let Some(file) = &self.file {
            self.disk.write(file, &bytes)?;
            self.waiting.clear();
            // Its loss would be made up for at the next start.
            let _ = self.disk.sync(file);
        }
        Ok(())
    }

    /// Writes the file anew when most of it says nothing any more.
    pub fn shorten(&mut self) -> Result<()> {
        let now = (self.clock)();
        let old = |line: &Line| now.since(line.at) > REMEMBER;
        let keeps = |listing: &Listing, line: &Line| match line.change {
            Change::Added(_) => listing.counts(line),
            Change::Gone(_) => !old(line),
            Change::Forgotten(_) => true,
        };
        let kept = self
            .listing
            .lines
            .iter()
            .filter(|line| keeps(&self.listing, line));
        if self.listing.lines.len() < kept.count() + SPARE {
            return Ok(());
        }
        let mut listing = std::mem::take(&mut self.listing);
        let dropped = listing
            .lines
            .iter()
            .filter(|line| matches!(line.change, Change::Gone(_)) && old(line));
        listing.floor = dropped
            .map(|line| line.n)
            .max()
            .unwrap_or(0)
            .max(listing.floor);
        let lines = std::mem::take(&mut listing.lines);
        listing.lines = lines
            .iter()
            .filter(|line| keeps(&listing, line))
            .cloned()
            .collect();
        self.listing = listing;
        let mut bytes = Vec::new();
        let floor = Floor {
            floor: self.listing.floor,
        };
        let failed = || Error::io("the list of files");
        serde_json::to_writer(&mut bytes, &floor).map_err(|error| failed()(error.into()))?;
        bytes.push(b'\n');
        for line in &self.listing.lines {
            serde_json::to_writer(&mut bytes, line).map_err(|error| failed()(error.into()))?;
            bytes.push(b'\n');
        }
        disk::replace(&*self.disk, &self.path, &bytes).map_err(failed())?;
        self.waiting.clear();
        self.reopen().map_err(failed())
    }
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
