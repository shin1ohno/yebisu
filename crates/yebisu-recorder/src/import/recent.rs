//! The facts of one night, read from the records themselves when a report is
//! made. The import rests and is behind; a session that still runs has written
//! its last words a second ago. Nothing is remembered, and no line is told.

use super::{
    Agent, Mask, Pace, Pass, Result, Roots, Sink,
    around::{Around, with_row},
    clock,
    cursor::Cursor,
    facts::Patterns,
    find::{Found, Kind, Mark, Root},
    json::{field, small},
    lines::{Lines, MAX_LINE},
    out::Out,
    reader::Reader,
    work::{Work, now},
};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
};
use yebisu_recall::model::{HostId, Moment, Place, TerminalUid};

/// Record files that are read for one night, the newest first.
const MAX_FILES: usize = 400;
/// Input of one file that is read: what an agent writes in some days.
const MAX_INPUT: u64 = 128 << 20;
/// A turn that began before the night is told from its start, if that was within
/// this time.
const BEFORE: u64 = 12 * 60 * 60 * 1000;
/// Files that are not worth looking for a place to begin at.
const SMALL: u64 = 8 << 20;
/// Input in which a line with a date has to be.
const NEAR: u64 = 64 << 20;

/// The session records that were written to since some moment.
pub struct Recent {
    host: HostId,
    roots: Vec<(Agent, Root)>,
    patterns: Patterns,
    files: Vec<Found>,
    times: (Moment, Moment),
    /// Places where records may be that could not be looked at, or files beyond
    /// the limit.
    pub unseen: u64,
}

impl Recent {
    /// Looks for the records with something from `from` to `to`.
    pub fn open(host: HostId, roots: &Roots, from: Moment, to: Moment) -> Result<Self> {
        let mut recent = Self {
            host,
            roots: Vec::new(),
            patterns: Patterns::new()?,
            files: Vec::new(),
            times: (from, to),
            unseen: 0,
        };
        for (agent, path) in [(Agent::Claude, &roots.claude), (Agent::Codex, &roots.codex)] {
            let root = match Root::open(path, agent) {
                Ok(Some(root)) => root,
                Ok(None) => continue,
                Err(_) => {
                    recent.unseen += 1;
                    continue;
                }
            };
            let files = &mut recent.files;
            let walk = root.walk(&mut |found| {
                // An output in a file of its own is no fact.
                if found.mark.moment() >= from && found.kind != Kind::Output {
                    files.push(found);
                }
            });
            recent.unseen += walk.unseen;
            recent.roots.push((agent, root));
        }
        let changed = |found: &Found| std::cmp::Reverse(found.mark.changed);
        recent.files.sort_by_key(changed);
        recent.unseen += recent.files.len().saturating_sub(MAX_FILES) as u64;
        recent.files.truncate(MAX_FILES);
        Ok(recent)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Tells `sink` the facts of one of them. Several can be read at once.
    pub fn read(&self, at: usize, mask: &dyn Mask, sink: &mut dyn Sink) {
        let Some(mut found) = self.files.get(at).cloned() else {
            return;
        };
        let Some((_, root)) = self.roots.iter().find(|(agent, _)| *agent == found.agent) else {
            return;
        };
        found.name(mask);
        let mut pass = Pass::default();
        let mut work = Work::new(Pace {
            bytes: MAX_INPUT,
            rest: 0.0,
        });
        let mut out = Out {
            mask,
            sink,
            patterns: &self.patterns,
            root,
            pass: &mut pass,
            place: Place {
                uid: TerminalUid([0; 16]),
                at: Moment(0),
                seq: 0,
            },
            latest: found.mark.moment().max(now()).plus(super::DAY),
            known: None,
            spare: 0,
            left_out: false,
        };
        let mut reader = Reader {
            host: self.host,
            found: &found,
            cursor: Cursor::default(),
            name: None,
            only: Some(self.times),
            around: Around {
                state: None,
                moved: &[],
                root,
                first: &mut HashMap::new(),
            },
        };
        reader.read(&mut out, &mut work);
    }
}

/// The lines of a large file from some hours before `from` on.
pub(super) fn begin(mut file: File, mark: Mark, from: Moment) -> Option<Lines> {
    if mark.size < SMALL {
        return None;
    }
    let from = Moment(from.0.saturating_sub(BEFORE));
    let offset = seek(&mut file, mark.size, from).ok()?;
    // More than is read at once: then the night itself comes first.
    let offset = offset.max(next_line(&mut file, mark.size.saturating_sub(MAX_INPUT)).ok()?);
    Lines::at(file, mark, offset).ok()
}

/// Where the first line begins that is not older than `from`, or one shortly
/// before it. The lines are in the order of time.
fn seek(file: &mut File, size: u64, from: Moment) -> io::Result<u64> {
    let (mut low, mut high) = (0, size);
    while high - low > SMALL / 8 {
        let middle = low + (high - low) / 2;
        let line = next_line(file, middle)?;
        match first_moment(file, line, high)? {
            Some(moment) if moment < from => low = line.max(low + 1),
            _ => high = middle,
        }
    }
    next_line(file, low)
}

/// The start of the first line at or behind `at`.
fn next_line(file: &mut File, at: u64) -> io::Result<u64> {
    let Some(before) = at.checked_sub(1) else {
        return Ok(0);
    };
    file.seek(SeekFrom::Start(before))?;
    let mut rest = BufReader::new(&*file).take(MAX_LINE as u64);
    Ok(before + rest.skip_until(b'\n')? as u64)
}

/// The first date in the lines from `from` to `to`.
fn first_moment(file: &mut File, from: u64, to: u64) -> io::Result<Option<Moment>> {
    file.seek(SeekFrom::Start(from))?;
    let mut rest = BufReader::new(&*file).take(to.saturating_sub(from).min(NEAR));
    let mut line = Vec::new();
    while rest.read_until(b'\n', &mut line)? > 0 {
        let moment = with_row(&mut line, |row| {
            clock::moment(&small(field(row, "timestamp"))?)
        });
        if let Some(moment) = moment.flatten() {
            return Ok(Some(moment));
        }
        line.clear();
    }
    Ok(None)
}

#[cfg(test)]
#[path = "recent_tests.rs"]
mod tests;
