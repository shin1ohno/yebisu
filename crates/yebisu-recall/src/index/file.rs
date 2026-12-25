//! One index file, open for reading.

use super::{
    BAD, Source,
    bits::Set,
    directory::{Directory, Entry, find},
    gram::wanted,
    scan::Candidate,
    unit::{Goes, Unit},
};
use crate::{
    Result,
    extract::Line,
    model::{Moment, Origin, Place, TerminalUid},
    segment::inflate::inflate,
};
use std::ops::ControlFlow;

/// Units that are read rather than narrowed down further,
const FEW: usize = 2;
/// once so many grams were looked for.
const ENOUGH: usize = 8;

/// The text of one terminal, or of one imported session record, in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    pub uid: TerminalUid,
    pub origin: Origin,
    /// The first and the last moment of any of its lines.
    pub first: Moment,
    pub last: Moment,
    /// Lines; one above 8 KiB counts once per 8 KiB.
    pub lines: u64,
}

/// An index file. Its directory is in memory; everything else is read when it
/// is asked for.
pub struct IndexFile<S> {
    source: S,
    pub(super) directory: Directory,
    streams: Vec<Stream>,
}

impl<S: Source> IndexFile<S> {
    pub fn open(source: S) -> Result<Self> {
        let directory = Directory::read(&source)?;
        let mut streams = Vec::with_capacity(directory.streams.len());
        for (number, (uid, origin)) in directory.streams.iter().enumerate() {
            let mut stream = Stream {
                uid: *uid,
                origin: *origin,
                first: Moment(u64::MAX),
                last: Moment(0),
                lines: 0,
            };
            for id in directory.units_of(number) {
                let unit = directory.units.get(*id as usize).ok_or(BAD)?;
                stream.first = stream.first.min(unit.first);
                stream.last = stream.last.max(unit.last);
                stream.lines += u64::from(unit.lines);
            }
            // A stream without text has no place in a file.
            if stream.lines == 0 {
                return Err(BAD);
            }
            streams.push(stream);
        }
        Ok(Self {
            source,
            directory,
            streams,
        })
    }

    /// What is in the file, by identity.
    pub fn streams(&self) -> &[Stream] {
        &self.streams
    }

    /// The first and the last moment of any line; `None` for an empty file.
    pub fn span(&self) -> Option<(Moment, Moment)> {
        let first = self.streams.iter().map(|stream| stream.first).min()?;
        let last = self.streams.iter().map(|stream| stream.last).max()?;
        Some((first, last))
    }

    /// Bytes of text, places included: what [`super::FULL`] limits.
    pub fn text_bytes(&self) -> u64 {
        let bytes = |unit: &Entry| u64::from(unit.unpacked);
        self.directory.units.iter().map(bytes).sum()
    }

    /// Bytes of memory that the open file takes, apart from its source.
    pub fn resident(&self) -> usize {
        self.directory.resident() + self.streams.capacity() * size_of::<Stream>()
    }

    /// Bytes of frames, of buckets and of the rest; units, buckets, frequent grams.
    pub fn sizes(&self) -> [u64; 6] {
        let frames = self
            .directory
            .buckets
            .first()
            .map_or(self.directory.end, |b| b.at);
        let lists = self.directory.end - frames;
        let rest = self.source.len() - u64::from(self.directory.end);
        [
            u64::from(frames),
            u64::from(lists),
            rest,
            self.units() as u64,
            self.directory.buckets.len() as u64,
            self.directory.frequent.len() as u64,
        ]
    }

    pub(super) fn units(&self) -> usize {
        self.directory.units.len()
    }

    pub(super) fn entry(&self, id: u32) -> Result<&Entry> {
        self.directory.units.get(id as usize).ok_or(BAD)
    }

    /// The unit before this one in its stream.
    pub(super) fn before(&self, unit: &Entry) -> Option<u32> {
        let units = self.directory.units_of(unit.stream as usize);
        units.get(unit.number.checked_sub(1)? as usize).copied()
    }

    pub(super) fn unit(&self, entry: &Entry) -> Result<Unit> {
        let mut frame = vec![0; entry.packed as usize];
        self.source.read_at(u64::from(entry.at), &mut frame)?;
        if crc32fast::hash(&frame) != entry.sum {
            return Err(BAD);
        }
        let content = inflate(&frame, entry.unpacked as usize)?;
        if content.len() != entry.unpacked as usize {
            return Err(BAD);
        }
        Unit::read(content, entry.lines as usize, entry.first)
    }

    /// The units in which a phrase may end, and those in which its signs may be
    /// there too, the newest last. `marked` is the end of the phrase.
    pub(super) fn candidates(&self, marked: &str) -> Result<(Vec<Candidate>, Vec<Candidate>)> {
        let wanted = wanted(marked, |stem| self.directory.is_frequent(stem));
        let mut set = Set::full(self.units());
        let mut signed = set.clone();
        if !self.directory.buckets.is_empty() {
            let mut bucket = Vec::new();
            for (looked, key) in wanted.grams.iter().enumerate() {
                let left = set.count();
                // Reading a few units costs less than every list of a long phrase.
                if left == 0 || left <= FEW && looked >= ENOUGH {
                    break;
                }
                self.narrow(*key, &mut bucket, &mut set)?;
            }
            signed = set.clone();
            for key in &wanted.signs {
                if signed.count() > 0 {
                    self.narrow(*key, &mut bucket, &mut signed)?;
                }
            }
        }
        // The newest unit has the lowest number.
        let list = |set: Set| -> Result<Vec<Candidate>> {
            let units = set.numbers().map(|id| Ok((self.entry(id)?.last, id)));
            let mut units = units.collect::<Result<Vec<_>>>()?;
            units.reverse();
            Ok(units)
        };
        Ok((list(set)?, list(signed)?))
    }

    /// Keeps the units that hold a gram.
    fn narrow(&self, key: u32, bucket: &mut Vec<u8>, set: &mut Set) -> Result<()> {
        let mut found = None;
        if let Some((at, bytes)) = self.directory.bucket(key) {
            bucket.resize(bytes as usize, 0);
            self.source.read_at(u64::from(at), bucket)?;
            found = find(bucket, key, self.units())?;
        }
        set.and(&found.unwrap_or_else(|| Set::empty(self.units())));
        Ok(())
    }

    /// The lines of a stream whose moment is `from`, `to` or between them, in the
    /// order in which they were written, until `take` breaks. An unknown stream
    /// has none.
    pub fn lines(
        &self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        mut take: impl FnMut(Line) -> ControlFlow<()>,
    ) -> Result<()> {
        let Ok(stream) = self.streams.binary_search_by_key(&uid, |stream| stream.uid) else {
            return Ok(());
        };
        let mut long: Option<Line> = None;
        for id in self.directory.units_of(stream) {
            let entry = self.entry(*id)?;
            if entry.last < from || entry.first > to {
                continue;
            }
            let unit = self.unit(entry)?;
            for (line, spot) in unit.spots()?.into_iter().enumerate() {
                let goes = unit.goes(line);
                if spot.at < entry.first || spot.at > entry.last {
                    return Err(BAD);
                }
                if spot.at < from || spot.at > to {
                    continue;
                }
                let mut whole = long.take().unwrap_or_else(|| Line {
                    place: Place {
                        uid,
                        at: spot.at,
                        seq: spot.seq,
                    },
                    until: spot.until,
                    text: String::new(),
                    joins_next: false,
                });
                whole.text.push_str(unit.line(line));
                whole.joins_next = goes == Goes::Joins;
                if goes == Goes::On {
                    long = Some(whole);
                } else if take(whole).is_break() {
                    return Ok(());
                }
            }
        }
        // Only a damaged file ends inside a line.
        if long.is_none() { Ok(()) } else { Err(BAD) }
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "file_tests.rs"]
mod tests;
