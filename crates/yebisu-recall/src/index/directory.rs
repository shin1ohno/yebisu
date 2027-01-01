//! What a file holds and where: read once, when it is opened.
//!
//! ```text
//! directory  streams: count, and for each: uid, origin
//!            units, from the newest: count, and for each: bytes of its frame,
//!                bytes unpacked, checksum of the frame, stream, number in the
//!                stream, lines, last moment, first moment
//!            frequent grams: count, stems as steps
//!            buckets: count, and for each: first key, bytes
//! foot       bytes and checksum of the directory, version, "YRIX"
//! ```

use super::{
    BAD, Source,
    bits::{List, Set},
    gram::STEM_BITS,
    unit::{LEAST, LINES, MOST},
};
use crate::{
    Error, Result,
    codec::Reader,
    model::{Moment, Origin, TerminalUid},
};

const WHAT: &str = "index file";
const MARK: [u8; 4] = *b"YRIX";
const VERSION: u8 = 1;
pub(super) const FOOT: usize = 4 + 4 + 1 + 4;
/// Bytes of a directory. One of a full file takes about a quarter of a megabyte,
/// one with as many units, streams and stems as there may be about nine.
const MAX_DIRECTORY: u64 = 10 << 20;
/// Units of a file: 64 MB of text have about 7,000.
pub(super) const MAX_UNITS: usize = 1 << 17;
/// Every unit of a file with no more units is read on every search, which takes
/// a few milliseconds; lists would take more room than its text.
pub(super) const SMALL: usize = 32;
/// Frequent stems of a file: a full one has about 16,000.
pub(super) const MAX_FREQUENT: usize = 1 << 19;
/// Bytes of text of a file, places included. It bounds what one search unpacks.
pub(super) const MAX_TEXT: u64 = 256 << 20;
/// Bytes at which a bucket ends. Each has as many, but the last.
pub(super) const BUCKET: usize = 2 << 10;
const MAX_BUCKET: u64 = 64 << 10;
/// Its last list may take a bit for each unit.
const _: () = assert!(BUCKET + MAX_UNITS / 8 + 16 < MAX_BUCKET as usize);
/// Bytes of a bucket's checksum.
pub(super) const SUM: usize = 4;

/// A unit as the directory lists it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Entry {
    /// Where its frame starts.
    pub at: u32,
    pub packed: u32,
    pub unpacked: u32,
    pub sum: u32,
    pub stream: u32,
    /// Counts the units of the stream.
    pub number: u32,
    pub lines: u32,
    /// Lines of the stream before it.
    pub before: u32,
    pub first: Moment,
    pub last: Moment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bucket {
    /// Its first key.
    pub key: u32,
    pub at: u32,
}

#[derive(Debug, Default)]
pub(super) struct Directory {
    pub streams: Vec<(TerminalUid, Origin)>,
    /// The newest last moment first.
    pub units: Vec<Entry>,
    /// Units by stream and number.
    pub order: Vec<u32>,
    /// Where each stream starts in `order`, and the end.
    pub starts: Vec<u32>,
    /// Stems, sorted.
    pub frequent: Vec<u32>,
    /// None in a file so small that every unit is read.
    pub buckets: Vec<Bucket>,
    /// Where the last bucket ends.
    pub end: u32,
}

fn origin(code: u8) -> Result<Origin> {
    Ok(match code {
        0 => Origin::Core,
        1 => Origin::Herdr1,
        2 => Origin::ClaudeRecord,
        3 => Origin::CodexRecord,
        _ => return Err(BAD),
    })
}

#[cfg(feature = "write")]
fn origin_code(origin: Origin) -> u8 {
    match origin {
        Origin::Core => 0,
        Origin::Herdr1 => 1,
        Origin::ClaudeRecord => 2,
        Origin::CodexRecord => 3,
    }
}

fn small(from: &mut Reader<'_>) -> Result<u32> {
    u32::try_from(from.number(WHAT)?).map_err(|_| BAD)
}

impl Directory {
    pub fn read(source: &(impl Source + ?Sized)) -> Result<Self> {
        let len = source.len();
        let at = len.checked_sub(FOOT as u64).ok_or(Error::Truncated(WHAT))?;
        let mut foot = [0; FOOT];
        source.read_at(at, &mut foot)?;
        let mut from = Reader::new(&foot);
        let bytes = u64::from(u32::from_le_bytes(from.array(WHAT)?));
        let sum = u32::from_le_bytes(from.array(WHAT)?);
        let version = from.byte(WHAT)?;
        if from.array(WHAT)? != MARK {
            return Err(BAD);
        }
        if version != VERSION {
            return Err(Error::Version {
                what: WHAT,
                version: u32::from(version),
            });
        }
        if bytes > MAX_DIRECTORY {
            return Err(Error::TooLarge {
                what: WHAT,
                got: bytes,
                limit: MAX_DIRECTORY,
            });
        }
        let start = at.checked_sub(bytes).ok_or(Error::Truncated(WHAT))?;
        let mut directory = vec![0; bytes as usize];
        source.read_at(start, &mut directory)?;
        if crc32fast::hash(&directory) != sum {
            return Err(BAD);
        }
        let mut from = Reader::new(&directory);
        let read = Self::parse(&mut from, start)?;
        if from.is_empty() && u64::from(read.end) == start {
            Ok(read)
        } else {
            Err(BAD)
        }
    }

    /// `end` is where the directory starts.
    fn parse(from: &mut Reader<'_>, end: u64) -> Result<Self> {
        let mut read = Self::default();
        // Each count is bounded by the least that one of its things takes.
        for _ in 0..from.count(MAX_UNITS.min(from.remaining() / 17), WHAT)? {
            let uid = TerminalUid(from.array(WHAT)?);
            read.streams.push((uid, origin(from.byte(WHAT)?)?));
        }
        if !read.streams.is_sorted_by(|a, b| a.0 < b.0) {
            return Err(BAD);
        }
        read.read_units(from)?;
        read.sort_units()?;
        let count = from.count(MAX_FREQUENT, WHAT)?;
        read.frequent.reserve_exact(count);
        read.read_rising(from, count, STEM_BITS, |read, stem, _| {
            read.frequent.push(stem);
            Ok(())
        })?;
        let room = end.saturating_sub(u64::from(read.end)) as usize;
        let count = from.count(room.div_ceil(BUCKET), WHAT)?;
        read.buckets.reserve_exact(count);
        read.read_rising(from, count, STEM_BITS + 1, |read, key, from| {
            let bytes = from.number(WHAT)?;
            let is_short = |last: &Bucket| ((read.end - last.at) as usize) < BUCKET;
            if bytes > MAX_BUCKET || read.buckets.last().is_some_and(is_short) {
                return Err(BAD);
            }
            read.buckets.push(Bucket { key, at: read.end });
            read.end = read.end.checked_add(bytes as u32).ok_or(BAD)?;
            Ok(())
        })?;
        Ok(read)
    }

    /// Reads `count` rising numbers of so many bits, stored as steps.
    fn read_rising(
        &mut self,
        from: &mut Reader<'_>,
        count: usize,
        bits: u32,
        mut take: impl FnMut(&mut Self, u32, &mut Reader<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut next = 0_u64;
        for _ in 0..count {
            let number = next.checked_add(from.number(WHAT)?).ok_or(BAD)?;
            if number >> bits != 0 {
                return Err(BAD);
            }
            take(self, number as u32, from)?;
            next = number + 1;
        }
        Ok(())
    }

    fn read_units(&mut self, from: &mut Reader<'_>) -> Result<()> {
        let count = from.count(MAX_UNITS.min(from.remaining() / 11), WHAT)?;
        self.units.reserve_exact(count);
        let mut text = 0;
        let mut newest = None;
        for _ in 0..count {
            let packed = small(from)?;
            let unpacked = small(from)?;
            let sum = u32::from_le_bytes(from.array(WHAT)?);
            let (stream, number, lines) = (small(from)?, small(from)?, small(from)?);
            let step = from.number(WHAT)?;
            let last = match newest {
                None => step,
                Some(newer) => u64::checked_sub(newer, step).ok_or(BAD)?,
            };
            newest = Some(last);
            let first = last.checked_sub(from.number(WHAT)?).ok_or(BAD)?;
            text += u64::from(unpacked);
            if unpacked as usize > MOST
                || text > MAX_TEXT
                || lines > unpacked / LEAST as u32
                || lines as usize > LINES
                || stream as usize >= self.streams.len()
                || number as usize >= count
            {
                return Err(BAD);
            }
            self.units.push(Entry {
                at: self.end,
                packed,
                unpacked,
                sum,
                stream,
                number,
                lines,
                before: 0,
                first: Moment(first),
                last: Moment(last),
            });
            self.end = self.end.checked_add(packed).ok_or(BAD)?;
        }
        Ok(())
    }

    /// Finds each stream's units, which must be numbered without holes.
    pub fn sort_units(&mut self) -> Result<()> {
        let mut starts = vec![0_u32; self.streams.len() + 1];
        for unit in &self.units {
            starts[unit.stream as usize + 1] += 1;
        }
        for stream in 1..starts.len() {
            starts[stream] += starts[stream - 1];
        }
        let mut order = vec![u32::MAX; self.units.len()];
        for (id, unit) in self.units.iter().enumerate() {
            let at = starts[unit.stream as usize].saturating_add(unit.number);
            *order.get_mut(at as usize).ok_or(BAD)? = id as u32;
        }
        let mut before = 0;
        // Two units of one place leave another place empty, which is no unit.
        for id in &order {
            let unit = self.units.get_mut(*id as usize).ok_or(BAD)?;
            if unit.number == 0 {
                before = 0;
            }
            unit.before = before;
            // Fewer than a quarter of `MAX_TEXT` all together.
            before += unit.lines;
        }
        (self.order, self.starts) = (order, starts);
        Ok(())
    }

    /// The units of a stream, from the oldest.
    pub fn units_of(&self, stream: usize) -> &[u32] {
        let start = self.starts.get(stream).copied().unwrap_or(0) as usize;
        let end = self.starts.get(stream + 1).copied().unwrap_or(0) as usize;
        self.order.get(start..end).unwrap_or_default()
    }

    pub fn is_frequent(&self, stem: u32) -> bool {
        self.frequent.binary_search(&stem).is_ok()
    }

    /// Where the bucket is that has `key`, if any has.
    pub fn bucket(&self, key: u32) -> Option<(u32, u32)> {
        let after = self.buckets.partition_point(|bucket| bucket.key <= key);
        let bucket = self.buckets.get(after.checked_sub(1)?)?;
        let end = self.buckets.get(after).map_or(self.end, |next| next.at);
        Some((bucket.at, end - bucket.at))
    }

    /// Bytes held in memory.
    pub fn resident(&self) -> usize {
        fn bytes<T>(held: &Vec<T>) -> usize {
            held.capacity() * size_of::<T>()
        }
        bytes(&self.streams)
            + bytes(&self.units)
            + bytes(&self.order)
            + bytes(&self.starts)
            + bytes(&self.frequent)
            + bytes(&self.buckets)
    }

    /// Appends the directory and the foot.
    #[cfg(feature = "write")]
    pub fn write(&self, file: &mut Vec<u8>) -> Result<()> {
        use crate::codec::Writer;
        let mut out = Vec::new();
        out.number(self.streams.len() as u64);
        for (uid, origin) in &self.streams {
            out.extend_from_slice(&uid.0);
            out.push(origin_code(*origin));
        }
        out.number(self.units.len() as u64);
        let mut newer = None;
        for unit in &self.units {
            out.number(u64::from(unit.packed));
            out.number(u64::from(unit.unpacked));
            out.extend_from_slice(&unit.sum.to_le_bytes());
            out.number(u64::from(unit.stream));
            out.number(u64::from(unit.number));
            out.number(u64::from(unit.lines));
            out.number(newer.map_or(unit.last.0, |newer: u64| newer - unit.last.0));
            out.number(unit.last.0 - unit.first.0);
            newer = Some(unit.last.0);
        }
        out.number(self.frequent.len() as u64);
        let mut next = 0;
        for stem in &self.frequent {
            out.number(u64::from(*stem) - next);
            next = u64::from(*stem) + 1;
        }
        out.number(self.buckets.len() as u64);
        next = 0;
        for (at, bucket) in self.buckets.iter().enumerate() {
            let end = self.buckets.get(at + 1).map_or(self.end, |next| next.at);
            out.number(u64::from(bucket.key) - next);
            out.number(u64::from(end - bucket.at));
            next = u64::from(bucket.key) + 1;
        }
        let bytes = u32::try_from(out.len()).map_err(|_| BAD)?;
        // Growing by doubling would take the room of another file.
        file.reserve_exact(out.len() + FOOT);
        file.extend_from_slice(&out);
        file.extend_from_slice(&bytes.to_le_bytes());
        file.extend_from_slice(&crc32fast::hash(&out).to_le_bytes());
        file.push(VERSION);
        file.extend_from_slice(&MARK);
        Ok(())
    }
}

/// Looks for a key in a bucket: the units of its list.
pub(super) fn find(bucket: &[u8], key: u32, units: usize) -> Result<Option<Set>> {
    let mut from = Reader::new(bucket);
    let sum = u32::from_le_bytes(from.array(WHAT)?);
    if crc32fast::hash(&bucket[SUM..]) != sum {
        return Err(BAD);
    }
    let key = u64::from(key);
    let mut at = from.number(WHAT)?;
    loop {
        let list = List::read(&mut from, units)?;
        if at == key {
            return list.unpack(units).map(Some);
        }
        if at > key || from.is_empty() {
            return Ok(None);
        }
        at = from
            .number(WHAT)?
            .checked_add(at)
            .and_then(|at| at.checked_add(1))
            .ok_or(BAD)?;
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "directory_tests.rs"]
mod tests;
