//! One index file, open for reading.

use super::{
    BAD, Source,
    bits::Set,
    directory::{Directory, Entry, SMALL, find},
    gram::{some_of, wanted},
    query::Words,
    scan::{BACK, Candidate},
    unit::{FOLDED, Goes, HOUR, LINES, TEXT, Unit},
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
/// The least that a unit with enough text folds to. Of what is counted, two bytes
/// may stand for signs at the start of each line and behind each character.
const FULL: usize = (FOLDED - 2 * LINES) / 3;
/// Places before the end of a long phrase whose grams are looked for.
const PLACES: usize = 24;

/// The text of one terminal, or of one imported session record, in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stream {
    pub uid: TerminalUid,
    pub origin: Origin,
    /// The first and the last moment of any of its lines.
    pub first: Moment,
    pub last: Moment,
    /// Lines; one above 16 KiB counts as several. No terminal and no session
    /// record gives such a line.
    pub lines: u64,
}

/// An index file. Its directory is in memory; everything else is read when it
/// is asked for.
pub struct IndexFile<S> {
    pub(super) source: S,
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
    pub(super) fn is_of_terminal(&self, id: u32) -> bool {
        let stream = self.entry(id).map(|entry| entry.stream as usize);
        let stream = stream.ok().and_then(|stream| self.streams.get(stream));
        stream.is_some_and(|stream| stream.origin.replays())
    }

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
    /// there too, the best last.
    pub(super) fn candidates(&self, words: &Words) -> Result<(Vec<Candidate>, Vec<Candidate>)> {
        let is_frequent = |stem| self.directory.is_frequent(stem);
        let wanted = wanted(&words.marked, is_frequent);
        let mut set = Set::full(self.units());
        let mut signed = set.clone();
        // A larger file without lists holds nothing that one can look for.
        if self.units() > SMALL {
            let mut bucket = Vec::new();
            for (looked, key) in wanted.grams.iter().enumerate() {
                let left = set.count();
                // Reading a few units costs less than every list of a long phrase.
                if left == 0 || left <= FEW && looked >= ENOUGH {
                    break;
                }
                set.and(&self.holding(*key, &mut bucket)?);
            }
            // The end of a pasted text may be a common one.
            let front = some_of(&words.front, PLACES, is_frequent);
            for (looked, key) in front.iter().enumerate() {
                let left = set.count();
                if left <= FEW || looked > left {
                    break;
                }
                let holding = self.holding(*key, &mut bucket)?;
                set.and(&self.reached(&holding, words.text.len()));
            }
            signed = set.clone();
            for key in &wanted.signs {
                if signed.count() > 0 {
                    signed.and(&self.holding(*key, &mut bucket)?);
                }
            }
        }
        let list = |set: Set| -> Result<Vec<Candidate>> {
            let units = set.numbers().map(|id| Ok((self.entry(id)?.last, id)));
            let mut units = units.collect::<Result<Vec<_>>>()?;
            // The best unit has the lowest number, unless an older version wrote
            // the file.
            units.reverse();
            let rank = |(last, id): &Candidate| {
                let unit = self.directory.units.get(*id as usize);
                (*last, unit.map(|unit| (unit.stream, unit.number)))
            };
            if !units.is_sorted_by_key(rank) {
                units.sort_unstable_by_key(rank);
            }
            Ok(units)
        };
        Ok((list(set)?, list(signed)?))
    }

    /// The units that hold a gram.
    fn holding(&self, key: u32, bucket: &mut Vec<u8>) -> Result<Set> {
        let mut found = None;
        if let Some((at, bytes)) = self.directory.bucket(key) {
            bucket.resize(bytes as usize, 0);
            self.source.read_at(u64::from(at), bucket)?;
            found = find(bucket, key, self.units())?;
        }
        Ok(found.unwrap_or_else(|| Set::empty(self.units())))
    }

    /// The units in which a phrase of so many bytes may end that began in one of
    /// these.
    fn reached(&self, units: &Set, bytes: usize) -> Set {
        let mut reached = Set::empty(self.units());
        for stream in 0..self.streams.len() {
            // Units that are still in reach, and full ones that the phrase can
            // run through.
            let (mut left, mut through) = (0, 0);
            let ids = self.directory.units_of(stream);
            for (at, id) in ids.iter().enumerate() {
                let id = *id as usize;
                if units.has(id) {
                    (left, through) = (BACK + 1, bytes / FULL);
                } else if left > 0 && self.is_full(id, ids.get(at + 1)) {
                    match through.checked_sub(1) {
                        Some(less) => through = less,
                        // It may still end here.
                        None => left = 1,
                    }
                }
                if left > 0 {
                    reached.set(id);
                    left -= 1;
                }
            }
        }
        reached
    }

    /// Whether a unit ended because it had enough folded text, and not for one of
    /// the other reasons.
    fn is_full(&self, id: usize, next: Option<&u32>) -> bool {
        let unit = |id: usize| self.directory.units.get(id);
        let Some((unit, next)) = unit(id).zip(next.and_then(|next| unit(*next as usize))) else {
            return false;
        };
        let span = unit.last.max(next.last).since(unit.first.min(next.first));
        span <= HOUR && (unit.lines as usize) < LINES && (unit.unpacked as usize) < TEXT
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
