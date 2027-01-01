//! The list of files that the iPad fetches, as a file of its own, `changes`: one
//! line of JSON for each file that came or went, numbered for ever. The number
//! is the cursor of a sync, so a sync goes on after any restart of either side.
//!
//! The files themselves are the truth. A start compares them with the list and
//! adds what a crash left out.

use super::disk::{self, Disk};
use crate::{Error, Result, journal::whole_lines};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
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
/// Set in the cursor of a reading that began from nothing and is not at its end.
/// Such a reader misses nothing below `floor`: what went before it began was never
/// named to it.
const BEGUN: u64 = 1 << 63;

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
    /// The number of the last change, whose line may be gone.
    #[serde(default)]
    last: u64,
}

fn is_old(line: &Line, now: Moment) -> bool {
    now.since(line.at) > REMEMBER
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
    /// Terminals of which only the line that says so is left.
    forgotten: HashSet<TerminalUid>,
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
            } else if let Ok(Floor { floor, last }) = serde_json::from_slice(line) {
                listing.floor = floor;
                listing.last = listing.last.max(floor).max(last);
            }
        }
        Ok(listing)
    }

    fn take(&mut self, line: Line) {
        self.last = self.last.max(line.n);
        match &line.change {
            Change::Added(info) if self.is_of_forgotten(&info.name) => {}
            Change::Added(info) => {
                self.files.insert(info.name.clone(), line.n);
            }
            Change::Gone(name) => {
                self.files.remove(name);
            }
            Change::Forgotten(uid) => {
                self.forgotten.insert(*uid);
                self.files.retain(
                    |name, _| !matches!(name, FileName::Segment { uid: of, .. } if of == uid),
                );
            }
        }
        self.lines.push(line);
    }

    fn is_of_forgotten(&self, name: &FileName) -> bool {
        matches!(name, FileName::Segment { uid, .. } if self.forgotten.contains(uid))
    }

    /// Whether a line still says something.
    fn counts(&self, line: &Line) -> bool {
        match &line.change {
            Change::Added(info) => self.files.get(&info.name) == Some(&line.n),
            // The other line says more.
            Change::Gone(name) => !self.is_of_forgotten(name),
            Change::Forgotten(_) => true,
        }
    }

    /// Whether a line has to stay when the file is written anew.
    fn keeps(&self, line: &Line, now: Moment) -> bool {
        self.counts(line) && !(matches!(line.change, Change::Gone(_)) && is_old(line, now))
    }

    /// Whether a line names a forgotten terminal and is not the one that says so.
    fn is_trace(&self, line: &Line) -> bool {
        match &line.change {
            Change::Added(FileInfo { name, .. }) | Change::Gone(name) => self.is_of_forgotten(name),
            Change::Forgotten(_) => false,
        }
    }

    pub fn is_forgotten(&self, uid: TerminalUid) -> bool {
        self.forgotten.contains(&uid)
    }

    /// Whether the file is there, as far as the list knows.
    pub fn has(&self, name: &FileName) -> bool {
        self.files.contains_key(name)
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
        let begun = cursor.filter(|cursor| cursor & BEGUN != 0);
        let begun = begun.map(|cursor| cursor & !BEGUN);
        let begun = begun.filter(|cursor| *cursor <= self.last);
        let known = cursor.filter(|cursor| (self.floor..=self.last).contains(cursor));
        let known = begun.or(known);
        let is_whole = begun.is_some() || known.is_none();
        let start = known.unwrap_or(0);
        let from = self.lines.partition_point(|line| line.n <= start);
        // One who starts from nothing has no use for what went. One whose cursor
        // is not known here may have what was forgotten since, and its report.
        let news = self.lines[from..].iter().filter(|line| {
            self.counts(line)
                && match line.change {
                    Change::Added(_) => true,
                    Change::Gone(_) => known.is_some(),
                    Change::Forgotten(_) => cursor.is_some(),
                }
        });
        let mut page: Vec<&Line> = news.take(MAX_CHANGES + 1).collect();
        let more = page.len() > MAX_CHANGES;
        page.truncate(MAX_CHANGES);
        let next = if more {
            page.last().map_or(start, |line| line.n) | if is_whole { BEGUN } else { 0 }
        } else {
            self.last
        };
        Tell::Changes {
            changes: page.into_iter().map(|line| line.change.clone()).collect(),
            next,
            more,
            reset: cursor.is_some() && known.is_none(),
            named: Vec::new(),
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
        file.set_len(whole_lines(&file)?)?;
        self.file = Some(file);
        Ok(())
    }

    pub fn added(&mut self, info: FileInfo) {
        self.change([Change::Added(info)]);
    }

    /// Adds changes. While the disk refuses they wait; a crash meanwhile costs
    /// nothing, for the next start finds the files. False says that they wait.
    pub fn change(&mut self, changes: impl IntoIterator<Item = Change>) -> bool {
        let at = (self.clock)();
        for change in changes {
            // Whoever adds it did not know yet.
            if matches!(&change, Change::Added(info) if self.listing.is_of_forgotten(&info.name)) {
                continue;
            }
            let line = Line {
                n: self.listing.next_number(),
                at,
                change,
            };
            self.waiting.push_back(line.clone());
            self.listing.take(line);
        }
        let written = self.write().is_ok();
        if !written {
            self.file = None;
        }
        written
    }

    /// Says that a terminal was forgotten, unless that was said before, and takes
    /// out every other line about it: they name its files and their times.
    pub fn forget(&mut self, uid: TerminalUid) -> Result<()> {
        let new = !self.listing.is_forgotten(uid);
        if !self.change(new.then_some(Change::Forgotten(uid))) {
            let full = io::ErrorKind::StorageFull.into();
            return Err(Error::io("the list of files")(full));
        }
        self.clear_traces()
    }

    /// Takes out what is still said of forgotten terminals.
    pub fn clear_traces(&mut self) -> Result<()> {
        let mut lines = self.listing.lines.iter();
        if lines.any(|line| self.listing.is_trace(line)) {
            self.rewrite()?;
        }
        Ok(())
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
        let mut kept = 0;
        for line in &self.listing.lines {
            kept += usize::from(self.listing.keeps(line, now));
        }
        if self.listing.lines.len() < kept + SPARE {
            return Ok(());
        }
        self.rewrite()
    }

    /// Writes the file anew with what still says something.
    fn rewrite(&mut self) -> Result<()> {
        let now = (self.clock)();
        let mut listing = std::mem::take(&mut self.listing);
        let dropped = listing
            .lines
            .iter()
            .filter(|line| matches!(line.change, Change::Gone(_)) && is_old(line, now));
        listing.floor = dropped
            .map(|line| line.n)
            .max()
            .unwrap_or(0)
            .max(listing.floor);
        let lines = std::mem::take(&mut listing.lines);
        listing.lines = lines
            .iter()
            .filter(|line| listing.keeps(line, now))
            .cloned()
            .collect();
        self.listing = listing;
        let mut bytes = Vec::new();
        let floor = Floor {
            floor: self.listing.floor,
            last: self.listing.last,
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
