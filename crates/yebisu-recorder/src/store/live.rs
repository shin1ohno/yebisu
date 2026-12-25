//! The unfinished segment of one terminal: a sealed file that grows.
//!
//! The first append says which segment it is and holds its first entries, so a
//! file that exists replays: `start, values masked, entries`. Every other one
//! holds `position, values masked, entries`; by its position it can still be read
//! when one before it is damaged.
//! The file is the only full copy: a segment is made from what is read back,
//! after ten minutes as after a crash, and memory holds only what the disk has
//! not got yet.

use super::{
    disk::{self, Disk},
    shown::is_keyframe,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use yebisu_recall::{
    Error, Result,
    codec::{Reader, Writer},
    event_code::Cursor,
    model::{Entry, Event, Gap, GapCause, HostId, MAX_PAYLOAD, Moment, PaintReason, TerminalUid},
    sealed::{Appender, Key},
    segment::{Builder, MAX_BODY},
};

/// Output in one segment.
pub(super) const MAX_RAW: u64 = 8 << 20;
/// Output between two keyframes.
pub(super) const KEY_EVERY: u64 = 512 << 10;
/// Content of one segment with paints and keyframes, which can be larger than
/// the output. One more event and a keyframe still fit a segment after this.
pub(super) const MAX_CONTENT: usize = MAX_BODY - 2 * MAX_PAYLOAD - (1 << 20);
/// Bytes of the file: the content, and what sealing small appends adds.
const MAX_FILE: u64 = 4 * MAX_BODY as u64;
/// Bytes of [`Start`] as JSON.
const MAX_START: usize = 4 << 10;

pub(super) fn label(uid: TerminalUid) -> String {
    format!("live {uid}")
}

/// What the segment will say about itself, and where it begins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Start {
    pub index: u32,
    pub at: Moment,
    pub seq: u64,
    pub previous: Option<[u8; 32]>,
    pub rules: String,
    /// The later appends of this file have a position.
    #[serde(default)]
    pub placed: bool,
}

impl Start {
    pub fn cursor(&self) -> Cursor {
        Cursor {
            at: self.at,
            seq: self.seq,
        }
    }
}

/// What a live file holds, as far as it is whole.
pub(super) struct Content {
    pub start: Start,
    pub entries: Vec<Entry>,
    pub masked: u64,
    /// How to go on with the file; `None` for content that has to go into a new
    /// one.
    pub end: Option<End>,
}

/// The end of what is whole in a file.
pub(super) struct End {
    /// Bytes before it.
    pub whole: u64,
    pub appender: Appender,
}

impl Content {
    pub fn read(key: &Key, uid: TerminalUid, file: &[u8]) -> Result<Self> {
        let (appends, appender, whole) = Appender::recover(key, &label(uid), file)?;
        let mut content = Self::of(appends)?;
        content.end = Some(End {
            whole: whole as u64,
            appender,
        });
        Ok(content)
    }

    /// What can still be read of a file that is damaged inside. Where something is
    /// missing there is a gap, and a blank screen after it: only what was drawn
    /// since then is sure to have been there. `before` says what the segment
    /// starts with, for a file whose own start is damaged. `None` when nothing
    /// reads.
    pub fn salvage(
        key: &Key,
        uid: TerminalUid,
        file: &[u8],
        before: impl FnOnce() -> (Start, Vec<Event>),
    ) -> Result<Option<Self>> {
        let found = Appender::salvage(key, &label(uid), file)?;
        let parts: Vec<Part> = found
            .later
            .iter()
            .filter_map(|append| Part::read(&append.plain).ok())
            .collect();
        let (mut content, mut next) = if found.appends.is_empty() {
            let (start, opening) = before();
            let at = start.at;
            let mut content = Self {
                start,
                entries: Vec::new(),
                masked: 0,
                end: None,
            };
            opening
                .into_iter()
                .for_each(|event| content.push(at, event));
            (content, None)
        } else {
            let content = Self::of(found.appends)?;
            let next = content.cursor().seq;
            (content, Some(next))
        };
        let mut read = next.is_some();
        for part in parts {
            // One of a segment that was closed already, or of an older version.
            if !content.start.placed || part.from.seq < next.unwrap_or(content.start.seq) {
                continue;
            }
            if next != Some(part.from.seq) {
                let at = part.from.at;
                let from = content.cursor().at;
                let gap = Gap {
                    cause: GapCause::Unexplained,
                    from,
                    to: at.max(from),
                    lines: None,
                };
                content.push(at, Event::Gap(gap));
                content.push(
                    at,
                    Event::Paint {
                        reason: PaintReason::AttachedAgain,
                        bytes: Vec::new(),
                    },
                );
            }
            read = true;
            next = Some(part.from.seq + part.entries.len() as u64);
            content.masked = content.masked.saturating_add(part.masked);
            for entry in part.entries {
                content.push(entry.at, entry.event);
            }
        }
        Ok(read.then_some(content))
    }

    fn push(&mut self, at: Moment, event: Event) {
        let Cursor { at: last, seq } = self.cursor();
        let at = at.max(last);
        self.entries.push(Entry { at, seq, event });
    }

    /// Joins the appends of a file, the first one included.
    fn of(appends: Vec<Vec<u8>>) -> Result<Self> {
        let mut appends = appends.into_iter();
        let first = appends.next().ok_or(Error::Truncated("live segment"))?;
        let mut from = Reader::new(&first);
        let start: Start = serde_json::from_slice(from.bytes(MAX_START, "live segment")?)
            .map_err(|_| Error::Invalid("live segment"))?;
        let mut content = Self {
            entries: Vec::new(),
            masked: 0,
            end: None,
            start,
        };
        let mut cursor = content.start.cursor();
        content.masked = entries(&mut cursor, &mut from, &mut content.entries)?;
        for append in appends {
            let mut from = Reader::new(&append);
            if content.start.placed && position(&mut from)? != cursor {
                return Err(Error::Invalid("live segment"));
            }
            let masked = entries(&mut cursor, &mut from, &mut content.entries)?;
            content.masked = content.masked.saturating_add(masked);
        }
        Ok(content)
    }

    pub fn cursor(&self) -> Cursor {
        self.entries
            .last()
            .map_or(self.start.cursor(), |entry| Cursor {
                at: entry.at,
                seq: entry.seq + 1,
            })
    }

    /// The segment, ready to be finished.
    pub fn build(self, uid: TerminalUid, host: HostId) -> Result<Builder> {
        let Start {
            index,
            previous,
            rules,
            ..
        } = &self.start;
        let first = self.start.cursor();
        let mut builder = Builder::new(uid, host, *index, first, *previous, rules.as_str());
        for entry in self.entries {
            builder.push(entry.at, &entry.event)?;
        }
        builder.note_masked(self.masked);
        Ok(builder)
    }
}

/// An append that was read alone.
struct Part {
    /// The position before its first entry.
    from: Cursor,
    entries: Vec<Entry>,
    masked: u64,
}

impl Part {
    fn read(append: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(append);
        let from = position(&mut reader)?;
        let (mut cursor, mut found) = (from, Vec::new());
        let masked = entries(&mut cursor, &mut reader, &mut found)?;
        Ok(Self {
            from,
            entries: found,
            masked,
        })
    }
}

fn position(from: &mut Reader<'_>) -> Result<Cursor> {
    Ok(Cursor {
        at: Moment(from.number("live segment")?),
        seq: from.number("live segment")?,
    })
}

/// Reads the rest of an append. Returns how many values were masked in it.
fn entries(cursor: &mut Cursor, from: &mut Reader<'_>, found: &mut Vec<Entry>) -> Result<u64> {
    let masked = from.number("masked values")?;
    while !from.is_empty() {
        let entry = cursor.read(from)?.known();
        // A newer recorder wrote it; copied without it, the numbers of the
        // entries would have a hole.
        found.push(entry.ok_or(Error::Version {
            what: "live segment",
            version: 0,
        })?);
    }
    Ok(masked)
}

/// The file, once there is one.
struct Written {
    file: Arc<File>,
    appender: Appender,
    whole: u64,
    /// A write failed, so more than `whole` may be there and the appender is
    /// ahead of it.
    torn: bool,
}

pub(super) struct Live {
    pub start: Start,
    /// The moment of the first entry.
    pub began: Option<Moment>,
    /// The position after the last entry, written or not.
    cursor: Cursor,
    /// The moment of the last entry in the file.
    saved: Option<Moment>,
    raw: u64,
    /// `raw` at the last keyframe.
    keyed: u64,
    content: usize,
    written: Option<Written>,
    /// The position after the last entry in the file.
    written_to: Cursor,
    /// Entries that are in no file yet, the oldest of them, and since when.
    pending: Vec<u8>,
    oldest: Option<(Moment, Instant)>,
    masked: u64,
    /// The first moment that a crash of the host could still take back.
    unsynced: Option<(Moment, Instant)>,
    /// The number of the first entry that it could.
    synced: u64,
}

/// Where [`Live::back_to`] goes back to.
pub(super) struct Mark {
    cursor: Cursor,
    raw: u64,
    keyed: u64,
    content: usize,
    pending: usize,
    oldest: Option<(Moment, Instant)>,
}

/// What saving came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Saved {
    Whole,
    /// The disk had lost entries that were written before. What waited was
    /// written after them and is lost with them.
    Lost,
}

impl Live {
    pub fn new(start: Start) -> Self {
        Self {
            cursor: start.cursor(),
            written_to: start.cursor(),
            start: Start {
                placed: true,
                ..start
            },
            began: None,
            saved: None,
            raw: 0,
            keyed: 0,
            content: 0,
            written: None,
            pending: Vec::new(),
            oldest: None,
            masked: 0,
            unsynced: None,
            synced: start.seq,
        }
    }

    /// Goes on with a file that an earlier run left. Content without a file is
    /// written to a new one, in place of whatever there is, by the next save.
    pub fn resume(path: &Path, content: Content) -> crate::Result<Self> {
        let mut live = Self::new(content.start.clone());
        let Some(end) = &content.end else {
            for entry in &content.entries {
                live.push(entry.at, &entry.event)?;
            }
            live.masked = content.masked;
            return Ok(live);
        };
        let failed = "the unfinished segment";
        let file = disk::open_append(path).map_err(crate::Error::io(failed))?;
        file.set_len(end.whole).map_err(crate::Error::io(failed))?;
        live.count(&content);
        live.start = content.start;
        live.written = content.end.map(|end| Written {
            file: Arc::new(file),
            appender: end.appender,
            whole: end.whole,
            torn: false,
        });
        Ok(live)
    }

    fn count(&mut self, content: &Content) {
        (self.raw, self.keyed, self.content) = (0, 0, 0);
        self.cursor = content.cursor();
        self.written_to = self.cursor;
        self.saved = Some(self.cursor.at);
        self.began = content.entries.first().map(|entry| entry.at);
        for entry in &content.entries {
            self.weigh(&entry.event, 16);
        }
    }

    fn weigh(&mut self, event: &Event, others: usize) {
        let bytes = match event {
            Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.len(),
            _ => 0,
        };
        self.content += bytes + others;
        if is_keyframe(event) {
            self.keyed = self.raw;
        } else {
            self.raw += bytes as u64;
        }
    }

    pub fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Until when a reader finds the recording; `None` before there is a file.
    pub fn saved(&self) -> Option<Moment> {
        self.saved
    }

    /// The position after what was written to the file.
    pub fn written_to(&self) -> Cursor {
        self.written_to
    }

    pub fn mark(&self) -> Mark {
        Mark {
            cursor: self.cursor,
            raw: self.raw,
            keyed: self.keyed,
            content: self.content,
            pending: self.pending.len(),
            oldest: self.oldest,
        }
    }

    /// Takes back what was pushed since `mark`, if nothing was saved since.
    pub fn back_to(&mut self, mark: Mark) {
        self.pending.truncate(mark.pending);
        self.cursor = mark.cursor;
        self.raw = mark.raw;
        self.keyed = mark.keyed;
        self.content = mark.content;
        self.oldest = mark.oldest;
    }

    /// Adds an entry in memory.
    pub fn push(&mut self, at: Moment, event: &Event) -> Result<()> {
        let before = self.pending.len();
        if let Err(error) = self.cursor.write(at, event, &mut self.pending) {
            self.pending.truncate(before);
            return Err(error);
        }
        self.oldest.get_or_insert((self.cursor.at, Instant::now()));
        self.began.get_or_insert(self.cursor.at);
        let others = match event {
            Event::Output(_) | Event::Paint { .. } => 16,
            _ => self.pending.len() - before,
        };
        self.weigh(event, others);
        Ok(())
    }

    pub fn note_masked(&mut self, values: u64) {
        self.masked += values;
    }

    /// Bytes that wait for the disk.
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// Since when something waits.
    pub fn waits_since(&self) -> Option<Instant> {
        self.oldest.map(|(_, since)| since)
    }

    /// The moment of the oldest entry that a crash of the host could take.
    pub fn unsafe_from(&self) -> Option<Moment> {
        let waits = self.oldest.map(|(at, _)| at);
        let unsynced = self.unsynced.map(|(at, _)| at);
        waits.into_iter().chain(unsynced).min()
    }

    pub fn wants_keyframe(&self) -> bool {
        self.raw - self.keyed >= KEY_EVERY
    }

    pub fn is_full(&self) -> bool {
        self.raw >= MAX_RAW || self.content >= MAX_CONTENT
    }

    /// Whether no segment could hold more.
    pub fn is_over(&self, more: usize) -> bool {
        self.content + more > MAX_BODY - (1 << 20)
    }

    /// Writes what waits. After an error it still waits.
    pub fn save(
        &mut self,
        disk: &dyn Disk,
        path: &Path,
        key: &Key,
        uid: TerminalUid,
    ) -> crate::Result<Saved> {
        let failed = crate::Error::io("the unfinished segment");
        if self.is_torn() && self.repair(path, key, uid)? == Saved::Lost {
            return Ok(Saved::Lost);
        }
        if self.pending.is_empty() {
            return Ok(Saved::Whole);
        }
        let mut append = Vec::with_capacity(self.pending.len() + 16);
        match &mut self.written {
            Some(written) => {
                if self.start.placed {
                    append.number(self.written_to.at.0);
                    append.number(self.written_to.seq);
                }
                append.number(self.masked);
                append.extend_from_slice(&self.pending);
                let block = written.appender.block(&append)?;
                if let Err(error) = disk.write(&written.file, &block) {
                    written.torn = true;
                    return Err(failed(error));
                }
                written.whole += block.len() as u64;
            }
            None => {
                let start =
                    serde_json::to_vec(&self.start).map_err(|_| Error::Invalid("live segment"))?;
                append.bytes(&start);
                append.number(self.masked);
                append.extend_from_slice(&self.pending);
                self.written = Some(first(disk, path, key, uid, &append).map_err(|e| match e {
                    First::Seal(error) => error.into(),
                    First::Disk(error) => failed(error),
                })?);
            }
        }
        self.saved = Some(self.cursor.at);
        self.written_to = self.cursor;
        self.masked = 0;
        self.pending.clear();
        // The room of one large paint is not kept for ever.
        self.pending.shrink_to(256 << 10);
        self.unsynced = self.unsynced.or(self.oldest);
        self.oldest = None;
        Ok(Saved::Whole)
    }

    /// Cuts off what a failed write left, and looks at what is there.
    fn repair(&mut self, path: &Path, key: &Key, uid: TerminalUid) -> crate::Result<Saved> {
        let failed = "the unfinished segment";
        let Some(written) = &mut self.written else {
            return Ok(Saved::Whole);
        };
        let set = written.file.set_len(written.whole);
        set.map_err(crate::Error::io(failed))?;
        let bytes = read(path).map_err(crate::Error::io(failed))?;
        let mut content = Content::read(key, uid, &bytes)?;
        let end = content.end.take().ok_or(Error::Invalid("live segment"))?;
        let whole = end.whole == written.whole;
        if !whole {
            let cut = written.file.set_len(end.whole);
            cut.map_err(crate::Error::io(failed))?;
        }
        let file = written.file.clone();
        if !whole {
            self.count(&content);
            self.pending.clear();
            self.oldest = None;
            self.unsynced = None;
            self.synced = self.synced.min(self.cursor.seq);
        }
        self.written = Some(Written {
            file,
            appender: end.appender,
            whole: end.whole,
            torn: false,
        });
        Ok(if whole { Saved::Whole } else { Saved::Lost })
    }

    /// The file to sync, if anything was written since the last time.
    pub fn sync(&mut self) -> Option<Arc<File>> {
        let written = self.written.as_ref()?;
        self.unsynced.take()?;
        self.synced = self.written_to.seq;
        Some(written.file.clone())
    }

    /// So many entries are safe, unless a sync has failed since.
    pub fn synced(&self) -> u64 {
        self.synced
    }

    pub fn unsynced_since(&self) -> Option<Instant> {
        self.unsynced.map(|(_, since)| since)
    }

    /// Whether [`Self::save`] has to look at the file before anything else.
    pub fn is_torn(&self) -> bool {
        self.written.as_ref().is_some_and(|written| written.torn)
    }

    /// The system said that written bytes did not reach the disk.
    pub fn doubt(&mut self) {
        if let Some(written) = &mut self.written {
            written.torn = true;
        }
    }

    /// Everything saved so far, read back.
    pub fn read_back(&self, path: &Path, key: &Key, uid: TerminalUid) -> crate::Result<Content> {
        let bytes = read(path).map_err(crate::Error::io("the unfinished segment"))?;
        let content = Content::read(key, uid, &bytes)?;
        if content.cursor() != self.cursor {
            return Err(Error::Truncated("live segment").into());
        }
        Ok(content)
    }
}

enum First {
    Seal(Error),
    Disk(io::Error),
}

/// Makes the file with its first append in it, or leaves none.
fn first(
    disk: &dyn Disk,
    path: &Path,
    key: &Key,
    uid: TerminalUid,
    append: &[u8],
) -> Result<Written, First> {
    let mut appender = Appender::new(key, &label(uid)).map_err(First::Seal)?;
    let mut bytes = appender.header();
    bytes.extend(appender.block(append).map_err(First::Seal)?);
    let new = disk::unfinished(path);
    let made = disk::create(&new).and_then(|file| {
        disk.write(&file, &bytes)?;
        fs::rename(&new, path)?;
        disk::sync_folder_of(path)?;
        Ok(file)
    });
    match made {
        Ok(file) => Ok(Written {
            file: Arc::new(file),
            appender,
            whole: bytes.len() as u64,
            torn: false,
        }),
        Err(error) => {
            // Whatever is left of it would only take room.
            let _ = disk::remove(&new);
            Err(First::Disk(error))
        }
    }
}

pub(super) fn read(path: &Path) -> io::Result<Vec<u8>> {
    disk::read(path, MAX_FILE)?.ok_or_else(|| io::ErrorKind::NotFound.into())
}

pub(super) fn path(folder: &Path) -> PathBuf {
    folder.join("live")
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
