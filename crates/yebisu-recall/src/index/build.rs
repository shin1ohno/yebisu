//! Making index files: from lines, and from other index files.
//!
//! Memory above the input stays below 100 MB for a full file: the file itself,
//! which is at most about as large as its text, and 30 MB to sort in.

use super::{
    BAD, IndexFile, Source, Stream,
    bits::pack,
    cut::{Cut, Cutter},
    directory::{BUCKET, Bucket, Directory, Entry, MAX_FREQUENT, MAX_TEXT, MAX_UNITS, SMALL, SUM},
    gram::{each, stem_of, texts},
    unit::Unit,
};
use crate::{
    Error, Result,
    codec::Writer,
    extract::Line,
    model::{Moment, Origin, TerminalUid},
};
use std::{
    cmp::Reverse,
    collections::HashMap,
    ops::{ControlFlow, RangeInclusive},
};
use zstd::bulk::{Compressor, Decompressor};

/// Bytes of text, places included, at which a file is full.
pub const FULL: u64 = 64 << 20;
const LEVEL: i32 = 9;
/// Postings that are sorted at once, 8 bytes each.
const POSTINGS: u64 = 7 << 19;

/// Turns lines into one index file.
///
/// The lines of one stream come in their order, those of several streams mixed
/// as they like. A line that joins the next one, but is the last of its stream,
/// is found alone; once files are merged, the match across the two is found too.
pub struct Builder {
    names: HashMap<TerminalUid, usize>,
    streams: Vec<Growing>,
    compressor: Compressor<'static>,
    /// Frames in the order in which units ended, which [`Entry::at`] counts.
    frames: Vec<Vec<u8>>,
    units: Vec<Entry>,
    text: u64,
}

struct Growing {
    uid: TerminalUid,
    origin: Origin,
    cutter: Cutter,
    units: u32,
}

impl Builder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            names: HashMap::new(),
            streams: Vec::new(),
            compressor: Compressor::new(LEVEL)?,
            frames: Vec::new(),
            units: Vec::new(),
            text: 0,
        })
    }

    /// Adds a line to the stream of its terminal, which is from `origin`.
    pub fn push(&mut self, origin: Origin, line: &Line) -> Result<()> {
        let uid = line.place.uid;
        let number = *self.names.entry(uid).or_insert_with(|| {
            self.streams.push(Growing {
                uid,
                origin,
                cutter: Cutter::default(),
                units: 0,
            });
            self.streams.len() - 1
        });
        let mut cuts = Vec::new();
        let growing = self.streams.get_mut(number).ok_or(BAD)?;
        growing.cutter.push(line, |cut| cuts.push(cut));
        cuts.into_iter().try_for_each(|cut| self.add(number, cut))
    }

    /// Bytes of text so far, places included.
    pub fn text_bytes(&self) -> u64 {
        let growing = |stream: &Growing| stream.cutter.bytes() as u64;
        self.text + self.streams.iter().map(growing).sum::<u64>()
    }

    /// Whether the file is as large as one should get. It takes more, up to four
    /// times as much.
    pub fn is_full(&self) -> bool {
        self.text >= FULL || self.units.len() + self.streams.len() >= MAX_UNITS / 2
    }

    pub fn is_empty(&self) -> bool {
        self.streams.is_empty()
    }

    fn add(&mut self, stream: usize, cut: Cut) -> Result<()> {
        self.text += cut.content.len() as u64;
        if self.text > MAX_TEXT || self.units.len() >= MAX_UNITS {
            return Err(Error::TooLarge {
                what: "index file",
                got: self.text,
                limit: MAX_TEXT,
            });
        }
        let mut frame = self.compressor.compress(&cut.content)?;
        frame.shrink_to_fit();
        let growing = self.streams.get_mut(stream).ok_or(BAD)?;
        self.units.push(Entry {
            at: self.frames.len() as u32,
            packed: frame.len() as u32,
            unpacked: cut.content.len() as u32,
            sum: crc32fast::hash(&frame),
            stream: stream as u32,
            number: growing.units,
            lines: cut.lines,
            before: 0,
            first: cut.first,
            last: cut.last,
        });
        growing.units += 1;
        self.frames.push(frame);
        Ok(())
    }

    /// Ends the unit that a stream has open. Only for one that gets no more.
    fn close(&mut self, stream: usize) -> Result<()> {
        let growing = self.streams.get_mut(stream).ok_or(BAD)?;
        let cut = growing.cutter.finish();
        cut.map_or(Ok(()), |cut| self.add(stream, cut))
    }

    /// The file. It depends on the lines of each stream alone, not on how the
    /// streams were mixed.
    pub fn finish(mut self) -> Result<Vec<u8>> {
        for stream in 0..self.streams.len() {
            self.close(stream)?;
        }
        let mut by_uid: Vec<usize> = (0..self.streams.len()).collect();
        by_uid.sort_unstable_by_key(|at| self.streams[*at].uid);
        let mut names = vec![0; by_uid.len()];
        for (name, at) in by_uid.iter().enumerate() {
            names[*at] = name as u32;
        }
        let mut units = self.units;
        for unit in &mut units {
            unit.stream = names[unit.stream as usize];
        }
        // As hits are ranked, so that of units that end together the best is read
        // first.
        units.sort_unstable_by_key(|unit| Reverse((unit.last, unit.stream, unit.number)));
        let mut out = Vec::with_capacity(self.frames.iter().map(Vec::len).sum());
        for unit in &mut units {
            let frame = std::mem::take(&mut self.frames[unit.at as usize]);
            unit.at = out.len() as u32;
            out.extend_from_slice(&frame);
        }
        let streams = by_uid.iter().map(|at| &self.streams[*at]);
        let mut directory = Directory {
            streams: streams.map(|stream| (stream.uid, stream.origin)).collect(),
            end: out.len() as u32,
            units,
            ..Directory::default()
        };
        if directory.units.len() > SMALL {
            let frequent = Texts::new(&directory, &out)?.frequent()?;
            directory.frequent = frequent;
            index(&mut directory, &mut out)?;
        }
        directory.write(&mut out)?;
        // Whoever gets the file may give up what it was made from. So it is
        // opened once before anybody relies on it.
        Directory::read(&out)?;
        out.shrink_to_fit();
        Ok(out)
    }
}

/// Reads the units back as they are indexed, one after the other.
struct Texts<'a> {
    units: &'a [Entry],
    file: &'a [u8],
    unpacker: Decompressor<'static>,
    marked: String,
}

impl<'a> Texts<'a> {
    fn new(directory: &'a Directory, file: &'a [u8]) -> Result<Self> {
        Ok(Self {
            units: &directory.units,
            file,
            unpacker: Decompressor::new()?,
            marked: String::new(),
        })
    }

    fn each(&mut self, step: usize, mut take: impl FnMut(u32, &str)) -> Result<()> {
        for (id, unit) in self.units.iter().enumerate().step_by(step) {
            let frame = unit.at as usize..(unit.at + unit.packed) as usize;
            let frame = self.file.get(frame).ok_or(BAD)?;
            let content = self.unpacker.decompress(frame, unit.unpacked as usize)?;
            let content = Unit::read(content, unit.lines as usize, unit.first)?;
            content.mark(&mut self.marked);
            take(id as u32, &self.marked);
        }
        Ok(())
    }

    /// The stems of grams of three and four characters that are in so many units
    /// that the next longer gram is worth its room.
    fn frequent(mut self) -> Result<Vec<u32>> {
        let step = self.units.len().div_ceil(SAMPLE);
        let sampled = self.units.len().div_ceil(step) as u32;
        let mut counts = [Counts::new(), Counts::new()];
        let mut found = Vec::new();
        let mut held = Vec::new();
        let mut unit = 0;
        self.each(step, |_, marked| {
            unit += 1;
            texts(marked, &mut held, |text| {
                for (counts, share) in counts.iter_mut().zip(&SHARES) {
                    for gram in text.windows(share.characters) {
                        let stem = stem_of(gram);
                        let count = u32::from(counts.add(stem, unit));
                        let is_wide = gram.iter().any(|c| *c >= '\u{1100}');
                        let per_mille = if is_wide { share.wide } else { share.narrow };
                        if count > 0 && count * 1000 > sampled * per_mille {
                            found.push(stem);
                        }
                    }
                }
            });
            if found.len() > 1 << 17 {
                unique(&mut found);
            }
        })?;
        unique(&mut found);
        found.truncate(MAX_FREQUENT);
        found.shrink_to_fit();
        Ok(found)
    }

    /// All keys, shared out so that each share gives as many postings as are
    /// sorted at once.
    fn shares(mut self, frequent: &Frequent) -> Result<Vec<RangeInclusive<u32>>> {
        const CELL: u32 = 20;
        let step = self.units.len().div_ceil(SAMPLE / 8);
        let mut cells = vec![0; 1 << (u32::BITS - CELL)];
        let (mut held, mut keys) = (Vec::new(), Vec::new());
        self.each(step, |_, marked| {
            keys.clear();
            each(
                marked,
                &mut held,
                &(0..=u32::MAX),
                |stem| frequent.has(stem),
                |key| keys.push(key),
            );
            unique(&mut keys);
            keys.iter()
                .for_each(|key| cells[(key >> CELL) as usize] += step as u64);
        })?;
        let mut shares = Vec::new();
        let (mut start, mut postings) = (0, 0);
        for (cell, more) in cells.iter().enumerate() {
            postings += more;
            let next = cells.get(cell + 1).copied().unwrap_or(u64::MAX);
            // A sample may be a little off.
            if postings.saturating_add(next) > POSTINGS / 10 * 9 {
                let end = ((cell as u32) << CELL) | ((1 << CELL) - 1);
                shares.push(start..=end);
                (start, postings) = (end.wrapping_add(1), 0);
            }
        }
        Ok(shares)
    }
}

/// Units that are asked which grams are frequent.
const SAMPLE: usize = 2048;

/// A gram of so many characters is frequent in more than so many units of a
/// thousand. Chinese, Japanese and Korean text is a part of the output only, so
/// the bar is lower for it. Lower bars make phrases that are nowhere faster to
/// refuse, and the file larger.
struct Share {
    characters: usize,
    narrow: u32,
    wide: u32,
}

const SHARES: [Share; 2] = [
    Share {
        characters: 3,
        narrow: 50,
        wide: 50,
    },
    Share {
        characters: 4,
        narrow: 200,
        wide: 100,
    },
];

/// Counts the units that hold each gram, by a part of its hash. Two grams that
/// share one count too often, which makes the file a little larger.
struct Counts(Vec<(u16, u16)>);

impl Counts {
    const BITS: u32 = 21;

    fn new() -> Self {
        Self(vec![(0, 0); 1 << Self::BITS])
    }

    /// The count after `unit` was added; 0 if it was counted already.
    fn add(&mut self, stem: u32, unit: u16) -> u16 {
        let at = stem.wrapping_mul(0x9e37_79b1) >> (u32::BITS - Self::BITS);
        let Some((count, last)) = self.0.get_mut(at as usize) else {
            return 0;
        };
        if *last == unit {
            return 0;
        }
        *last = unit;
        *count += 1;
        *count
    }
}

/// Appends the buckets. The postings of one share of the keys after the other
/// are collected and sorted, for all of them take more room than the text.
fn index(directory: &mut Directory, out: &mut Vec<u8>) -> Result<()> {
    let units = directory.units.len();
    let frequent = Frequent::new(&directory.frequent);
    let shares = Texts::new(directory, out)?.shares(&frequent)?;
    let mut buckets = Buckets::default();
    // Growing would double the room.
    let mut postings: Vec<u64> = Vec::with_capacity(POSTINGS as usize);
    let mut ids = Vec::new();
    for keys in &shares {
        postings.clear();
        let mut held = Vec::new();
        // Most repeats inside a unit are caught here, the others when they are
        // sorted.
        let mut seen = vec![u64::MAX; 1 << 13];
        Texts::new(directory, out)?.each(1, |id, marked| {
            each(
                marked,
                &mut held,
                keys,
                |stem| frequent.has(stem),
                |key| {
                    let posting = u64::from(key) << 32 | u64::from(id);
                    let slot = &mut seen[(key >> 1) as usize & 0x1fff];
                    if *slot != posting {
                        *slot = posting;
                        if postings.len() == POSTINGS as usize {
                            unique(&mut postings);
                        }
                        postings.push(posting);
                    }
                },
            );
        })?;
        unique(&mut postings);
        for list in postings.chunk_by(|a, b| a >> 32 == b >> 32) {
            let Some(key) = list.first().map(|posting| (posting >> 32) as u32) else {
                continue;
            };
            ids.clear();
            ids.extend(list.iter().map(|posting| *posting as u32));
            buckets.add(key, &ids, units, out);
        }
    }
    buckets.end(out);
    directory.buckets = buckets.table;
    directory.end = u32::try_from(out.len()).map_err(|_| BAD)?;
    Ok(())
}

/// Sorts and removes repeats.
fn unique<T: Ord>(values: &mut Vec<T>) {
    values.sort_unstable();
    values.dedup();
}

/// Frequent stems, for many quick questions.
struct Frequent {
    slots: Vec<u32>,
}

/// No stem: it has a bit more.
const FREE: u32 = u32::MAX;

impl Frequent {
    fn new(stems: &[u32]) -> Self {
        let mut slots = vec![FREE; (stems.len() * 2 + 1).next_power_of_two()];
        let mask = slots.len() - 1;
        for stem in stems {
            let mut at = *stem as usize & mask;
            while slots[at] != FREE {
                at = (at + 1) & mask;
            }
            slots[at] = *stem;
        }
        Self { slots }
    }

    fn has(&self, stem: u32) -> bool {
        let mask = self.slots.len() - 1;
        let mut at = stem as usize & mask;
        // More than half of the slots are free.
        while self.slots[at] != FREE {
            if self.slots[at] == stem {
                return true;
            }
            at = (at + 1) & mask;
        }
        false
    }
}

/// Writes lists in the order of their keys, a bucket at a time.
#[derive(Default)]
struct Buckets {
    table: Vec<Bucket>,
    held: Vec<u8>,
    next: u64,
}

impl Buckets {
    fn add(&mut self, key: u32, ids: &[u32], units: usize, out: &mut Vec<u8>) {
        if self.held.is_empty() {
            self.table.push(Bucket {
                key,
                at: out.len() as u32,
            });
            // The bucket's first list has its own key, not a step.
            self.held.number(u64::from(key));
        } else {
            self.held.number(u64::from(key) - self.next);
        }
        self.next = u64::from(key) + 1;
        pack(ids, units, key & 1 == 1, &mut self.held);
        if self.held.len() >= BUCKET - SUM {
            self.end(out);
        }
    }

    fn end(&mut self, out: &mut Vec<u8>) {
        if !self.held.is_empty() {
            // Growing by doubling would take as much memory again.
            if out.capacity() - out.len() < SUM + self.held.len() {
                out.reserve_exact(SUM + self.held.len() + (1 << 20));
            }
            out.extend_from_slice(&crc32fast::hash(&self.held).to_le_bytes());
            out.append(&mut self.held);
        }
    }
}

/// One file with the streams of `files` that `keep` keeps, the file that would
/// have been written at once: nothing in it tells what was left out. The files
/// come from the oldest, for one stream may go on from one to the next. `None`
/// when nothing is left.
pub fn rewrite<S: Source>(
    files: &[IndexFile<S>],
    keep: impl Fn(&Stream) -> bool,
) -> Result<Option<Vec<u8>>> {
    let mut builder = Builder::new()?;
    let mut uids: Vec<TerminalUid> = Vec::new();
    for file in files {
        let kept = file.streams().iter().filter(|stream| keep(stream));
        uids.extend(kept.map(|stream| stream.uid));
    }
    unique(&mut uids);
    for uid in uids {
        for file in files {
            let Ok(at) = file
                .streams()
                .binary_search_by_key(&uid, |stream| stream.uid)
            else {
                continue;
            };
            let Some(stream) = file.streams().get(at).filter(|stream| keep(stream)) else {
                continue;
            };
            let mut result = Ok(());
            file.lines(uid, Moment(0), Moment(u64::MAX), |line| {
                result = builder.push(stream.origin, &line);
                if result.is_ok() {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            })?;
            result?;
        }
        // It gets no more, so its last unit need not wait in memory.
        if let Some(stream) = builder.streams.len().checked_sub(1) {
            builder.close(stream)?;
        }
    }
    if builder.is_empty() {
        return Ok(None);
    }
    builder.finish().map(Some)
}

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
