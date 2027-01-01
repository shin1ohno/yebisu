//! The recorder's own life, as lines of JSON: starts, stops, signs of life,
//! losses, deletions. It names terminals by their identity only and holds
//! nothing that a terminal showed.
//!
//! What a crash leaves out of it can be told from it: the time from the last sign
//! of life to the next start is a gap in every recording that goes on.
//!
//! It is read in one pass that keeps only what still says something, so a file of
//! any length is read, and none is too long for the recorder to start.

use crate::{
    Error, Result,
    store::disk::{self, Disk},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fs::File,
    io::{self, BufRead, BufReader, ErrorKind, Read},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use yebisu_recall::model::{Gap, GapCause, Moment, TerminalUid};

/// Bytes of one line; ours are far shorter.
const MAX_LINE: u64 = 64 << 10;
/// Lines that say nothing any more after which the file is written anew.
const MANY: usize = 3_000;
/// Bytes that the file may grow by before it is written anew.
const MUCH: u64 = 16 << 20;
/// Lines of each [`Worth`] that are kept: some years of an ordinary host. A
/// series of crashes or a hostile program makes more, and then the oldest go.
const MAX_LINES: usize = 100_000;
/// Terminals in one [`Fact::Heard`]; more would not fit into a line.
pub(crate) const MOST_HEARD: usize = 1_000;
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
    /// Until when terminals were certainly heard, as the recorder found it when it
    /// started: the gaps of this start begin there. Not every terminal is in it.
    Heard {
        until: BTreeMap<TerminalUid, Moment>,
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
    /// The recorder itself stood still, held up by the host or by somebody. What was
    /// printed then is recorded with the time at which it went on.
    Stood {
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
        /// Segments among them that no index file covered: their text is lost.
        #[serde(default)]
        unread: u64,
    },
    /// A segment that does not read or is not there any more; `None` is the
    /// terminal's record.
    Damaged {
        uid: TerminalUid,
        index: Option<u32>,
    },
    /// The same of an index file.
    DamagedText {
        id: u64,
    },
    /// The clock is far ahead of `expected`: nothing is removed by its age until
    /// it has held for a day.
    ClockDoubted {
        expected: Moment,
    },
    /// The clock is right again, or has held for long enough.
    ClockTrusted,
    /// What an import could not take in: places that could not be looked at,
    /// records that went before they were read to their end, and records that do
    /// not open. Written when one of the numbers changes.
    NotImported {
        unseen: u64,
        lost: u64,
        unreadable: u64,
    },
    /// The disk refuses to take anything, or takes it again.
    Storage {
        works: bool,
    },
    /// Older lines were left out, for there were too many.
    Omitted {
        lines: u64,
    },
}

/// What a line is good for later.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Worth {
    /// It is needed for ever.
    Always,
    /// It says when a recorder ran.
    Life,
    /// The recordings say it too, or nothing depends on it.
    Note,
}

impl Fact {
    /// The terminal it is about.
    fn uid(&self) -> Option<TerminalUid> {
        match self {
            Self::Loss { uid, .. }
            | Self::Paused { uid }
            | Self::Resumed { uid }
            | Self::Forgotten { uid }
            | Self::Damaged { uid, .. } => Some(*uid),
            _ => None,
        }
    }

    fn worth(&self) -> Worth {
        match self {
            Self::Forgotten { .. } => Worth::Always,
            Self::Started { .. }
            | Self::Heard { .. }
            | Self::Alive { .. }
            | Self::Stopped { .. }
            | Self::Slept { .. }
            | Self::ClockDoubted { .. }
            | Self::ClockTrusted => Worth::Life,
            _ => Worth::Note,
        }
    }

    /// Whether it is about a terminal that was forgotten, and is not the line
    /// that says so.
    fn is_trace(&self, forgotten: &HashSet<TerminalUid>) -> bool {
        if let Self::Heard { until } = self {
            return until.keys().any(|uid| forgotten.contains(uid));
        }
        self.worth() != Worth::Always && self.uid().is_some_and(|uid| forgotten.contains(&uid))
    }

    /// It without what it says of forgotten terminals; `None` when that is all.
    fn without(&self, forgotten: &HashSet<TerminalUid>) -> Option<Self> {
        match self {
            Self::Heard { until } => {
                let mut until = until.clone();
                until.retain(|uid, _| !forgotten.contains(uid));
                (!until.is_empty()).then_some(Self::Heard { until })
            }
            fact => (!fact.is_trace(forgotten)).then(|| fact.clone()),
        }
    }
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

/// Reads what is whole and still says something. Lines of a newer version, and
/// one that a crash cut, are left out.
pub fn read(path: &Path) -> Result<Vec<Line>> {
    Ok(read_all(path).map_err(Error::io("the journal"))?.lines())
}

fn read_all(path: &Path) -> io::Result<Gist> {
    let mut found = Gist::default();
    let mut from = match File::open(path) {
        Ok(file) => BufReader::with_capacity(256 << 10, file),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(error),
    };
    let mut line = Vec::new();
    // Inside a line that is longer than any we write.
    let mut too_long = false;
    loop {
        line.clear();
        let read = from.by_ref().take(MAX_LINE).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(found);
        }
        let ends = line.ends_with(b"\n");
        if ends
            && !too_long
            && let Ok(line) = serde_json::from_slice(&line)
        {
            found.push(line);
        }
        too_long = !ends;
    }
}

/// Lines without those that say nothing any more.
#[derive(Default)]
struct Gist {
    lines: Vec<Line>,
    /// How many of each limited [`Worth`] there are.
    lives: usize,
    notes: usize,
    /// Older lines that were left out here or before.
    omitted: u64,
    /// Lines that were left out because later ones say the same.
    spare: usize,
}

impl Gist {
    fn push(&mut self, line: Line) {
        let spare = match line.fact {
            Fact::Omitted { lines } => {
                self.omitted += lines;
                return;
            }
            // The last sign of life says it all.
            Fact::Alive { .. } => self
                .lines
                .last()
                .is_some_and(|last| matches!(last.fact, Fact::Alive { .. }))
                .into(),
            // Of starts that led to nothing the first and the last do.
            Fact::Started { .. } => self.idle_start(),
            _ => 0,
        };
        self.lines.truncate(self.lines.len() - spare);
        self.lives -= spare;
        self.spare += spare;
        match line.fact.worth() {
            Worth::Always => {}
            Worth::Life => self.lives += 1,
            Worth::Note => self.notes += 1,
        }
        self.lines.push(line);
        if self.lives >= 2 * MAX_LINES || self.notes >= 2 * MAX_LINES {
            self.trim();
        }
    }

    /// The lines of the last start, if it led to nothing, like the one before.
    fn idle_start(&self) -> usize {
        let is_started = |line: &Line| matches!(line.fact, Fact::Started { .. });
        let belongs = |line: &&Line| is_started(line) || matches!(line.fact, Fact::Heard { .. });
        let mut last = self.lines.iter().rev().take_while(belongs);
        match last.position(is_started) {
            Some(lines) if last.any(is_started) => lines + 1,
            _ => 0,
        }
    }

    /// Leaves out the oldest lines of which there are too many.
    fn trim(&mut self) {
        let mut lives = self.lives.saturating_sub(MAX_LINES);
        let mut notes = self.notes.saturating_sub(MAX_LINES);
        self.lives -= lives;
        self.notes -= notes;
        self.omitted += (lives + notes) as u64;
        self.lines.retain(|line| {
            let left = match line.fact.worth() {
                Worth::Always => return true,
                Worth::Life => &mut lives,
                Worth::Note => &mut notes,
            };
            let goes = *left > 0;
            *left -= usize::from(goes);
            !goes
        });
    }

    fn lines(mut self) -> Vec<Line> {
        self.trim();
        if self.omitted > 0 {
            let at = self.lines.first().map(|line| line.at).unwrap_or_default();
            let lines = self.omitted;
            self.lines.insert(
                0,
                Line {
                    at,
                    fact: Fact::Omitted { lines },
                },
            );
        }
        self.lines
    }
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
    let mut found: Vec<Outage> = Vec::new();
    let mut whole: Option<Moment> = None;
    // As the last outage began by the last sign of life alone.
    let mut dated: Option<Moment> = None;
    for line in lines {
        let is_said = matches!(line.fact, Fact::Started { .. } | Fact::Heard { .. });
        dated = dated.filter(|_| is_said);
        match &line.fact {
            Fact::Started { .. } => {
                // One that was killed before its first sign of life knew
                // nothing for sure but its start.
                // Nor can a clock that was set back since say how long it took.
                dated = whole.filter(|from| *from < line.at);
                if let Some(from) = dated {
                    found.push(Outage {
                        from,
                        to: line.at,
                        slept: false,
                    });
                }
                whole = whole.or(Some(line.at));
            }
            // Every terminal that was listened to after that sign was heard until
            // then; the others have a gap of their own.
            Fact::Heard { until } => {
                if let (Some(dated), Some(outage)) = (dated, found.last_mut()) {
                    let later = until.values().filter(|until| **until > dated).min();
                    if let Some(later) = later.map(|later| (*later).min(outage.to)) {
                        let first = outage.from == dated;
                        outage.from = if first { later } else { outage.from.min(later) };
                    }
                }
            }
            Fact::Alive { whole: until } | Fact::Stopped { whole: until } => whole = Some(*until),
            Fact::Slept { from, to } => found.push(Outage {
                from: *from,
                to: *to,
                slept: true,
            }),
            _ => {}
        }
    }
    found
}

/// Until when terminals were certainly heard before each start, by its moment.
pub fn proofs(lines: &[Line]) -> HashMap<Moment, HashMap<TerminalUid, Moment>> {
    let mut found: HashMap<Moment, HashMap<_, _>> = HashMap::new();
    let mut start = None;
    for line in lines {
        match &line.fact {
            Fact::Started { .. } => start = Some(line.at),
            Fact::Heard { until } => {
                if let Some(start) = start {
                    let proofs = found.entry(start).or_default();
                    proofs.extend(until.iter().map(|(uid, until)| (*uid, *until)));
                }
            }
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
    /// Bytes of the file that are whole lines, and how many they were when it was
    /// written anew.
    len: u64,
    began: u64,
    /// Lines in the file that say nothing any more.
    spare: usize,
    waiting: VecDeque<Line>,
    /// Terminals of which it says nothing but that they were forgotten.
    forgotten: HashSet<TerminalUid>,
}

impl Journal {
    /// Opens it, and returns what is in it.
    pub fn open(path: PathBuf, disk: Arc<dyn Disk>) -> Result<(Self, Vec<Line>)> {
        let found = read_all(&path).map_err(Error::io("the journal"))?;
        let mut journal = Self {
            path,
            disk,
            file: None,
            len: 0,
            began: 0,
            spare: found.spare,
            waiting: VecDeque::new(),
            forgotten: HashSet::new(),
        };
        let lines = found.lines();
        journal.reopen().map_err(Error::io("the journal"))?;
        journal.forgotten = forgotten(&lines);
        let trace = |line: &Line| line.fact.is_trace(&journal.forgotten);
        let traces = lines.iter().any(trace);
        if traces || journal.is_long() {
            // A file that stays long is no harm.
            let _ = journal.write_anew(&lines);
        }
        Ok((journal, lines))
    }

    fn is_long(&self) -> bool {
        self.spare > MANY || self.len > self.began + MUCH
    }

    /// Opens the file, and cuts off a line that a crash or an error left half
    /// written.
    fn reopen(&mut self) -> io::Result<()> {
        let file = disk::open_append(&self.path)?;
        self.len = whole_lines(&file)?;
        file.set_len(self.len)?;
        self.file = Some(file);
        Ok(())
    }

    /// Adds a line and makes it last. While the disk refuses, the line waits for
    /// the next one. False says so.
    pub fn add(&mut self, at: Moment, fact: Fact) -> bool {
        let Some(fact) = fact.without(&self.forgotten) else {
            return true;
        };
        self.spare += usize::from(matches!(fact, Fact::Alive { .. }));
        if self.waiting.len() >= MAX_WAITING {
            let least = |line: &Line| line.fact.worth() != Worth::Always;
            let oldest = self.waiting.iter().position(least).unwrap_or(0);
            self.waiting.remove(oldest);
        }
        self.waiting.push_back(Line { at, fact });
        let written = self.flush();
        if written && self.is_long() {
            let _ = self.shorten();
            // It is tried again after as much more, not at every line.
            self.began = self.len;
            self.spare = 0;
        }
        written
    }

    /// Says that a terminal was forgotten, and takes out what else named it. False
    /// while the disk does not have the line.
    pub fn forget(&mut self, at: Moment, uid: TerminalUid) -> bool {
        if self.forgotten.insert(uid) {
            let forgotten = &self.forgotten;
            self.waiting.retain_mut(|line| {
                let rest = line.fact.without(forgotten);
                rest.is_some_and(|rest| {
                    line.fact = rest;
                    true
                })
            });
            let fact = Fact::Forgotten { uid };
            self.waiting.push_back(Line { at, fact });
        } else if self.waiting.is_empty() {
            return true;
        }
        let written = self.flush();
        if written {
            // A start does it if this does not.
            let _ = self.shorten();
        }
        written
    }

    /// Writes the lines that wait. False while the disk refuses them.
    fn flush(&mut self) -> bool {
        self.waiting.is_empty() || self.write().is_ok()
    }

    fn write(&mut self) -> io::Result<()> {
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

    /// Writes the file anew with what still says something, and without what
    /// else is known of forgotten terminals.
    fn shorten(&mut self) -> Result<()> {
        let lines = read(&self.path)?;
        self.write_anew(&lines)
    }

    fn write_anew(&mut self, lines: &[Line]) -> Result<()> {
        let kept = |line: &Line| {
            let fact = line.fact.without(&self.forgotten)?;
            Some(Line { at: line.at, fact })
        };
        let mut bytes = Vec::new();
        for line in lines.iter().filter_map(kept) {
            serde_json::to_writer(&mut bytes, &line)
                .map_err(|error| Error::io("the journal")(error.into()))?;
            bytes.push(b'\n');
        }
        disk::replace(&*self.disk, &self.path, &bytes).map_err(Error::io("the journal"))?;
        self.reopen().map_err(Error::io("the journal"))?;
        self.began = self.len;
        self.spare = 0;
        Ok(())
    }
}

/// How far a file has whole lines.
pub(crate) fn whole_lines(file: &File) -> io::Result<u64> {
    let mut buffer = vec![0; 64 << 10];
    let mut end = file.metadata()?.len();
    while end > 0 {
        let start = end.saturating_sub(buffer.len() as u64);
        let piece = &mut buffer[..(end - start) as usize];
        file.read_exact_at(piece, start)?;
        if let Some(at) = piece.iter().rposition(|byte| *byte == b'\n') {
            return Ok(start + at as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
