//! A terminal as an earlier run of the recorder left it, after a stop as after a
//! crash at any point.

use super::Tape;
use crate::{
    Error, Result,
    store::{
        Shared, disk,
        live::{self, Content, Live},
        meta::{self, Meta},
        shown::Shown,
    },
};
use std::{fs, io, path::Path};
use yebisu_recall::{
    model::{Entry, Event, Record, TerminalUid},
    sealed::Key,
    segment::{Segment, digest},
};

impl Tape {
    /// Goes on with what an earlier run left; `None` when there is nothing, or no
    /// key to read it with.
    pub fn load(cx: &Shared, uid: TerminalUid) -> Result<Option<Self>> {
        let folder = cx.root.terminal(uid);
        if !folder.is_dir() {
            return Ok(None);
        }
        let Some(key) = meta::load_key(&folder, cx.root.key(), uid)? else {
            return Ok(None);
        };
        let (mut meta, mut stale) = match Meta::load(&folder, &key, uid) {
            Ok(meta) => (meta, false),
            Err(Error::Recall(_)) => {
                cx.damaged(uid, None);
                (Meta::default(), true)
            }
            Err(error) => return Err(error),
        };
        stale |= join_segments(cx, uid, &folder, &key, &mut meta)?;
        let path = live::path(&folder);
        let content = read_live(cx, uid, &path, &key, &meta)?;
        let shown = match &content {
            Some(content) => Shown::after(&content.entries),
            None => last_shown(cx, uid, &folder, &key, &meta),
        };
        if let Some(record) = content
            .as_ref()
            .and_then(|content| last_record(&content.entries))
        {
            stale |= meta.record != *record;
            meta.record = record.clone();
        }
        let live = content
            .map(|content| Live::resume(&path, content))
            .transpose()
            .map_err(Error::io("the unfinished segment"))?;
        let mut tape = Self::with(cx, uid, folder, key, meta, shown);
        tape.at_home = true;
        tape.meta_stale = stale;
        tape.live = live;
        Ok(Some(tape))
    }
}

fn last_record(entries: &[Entry]) -> Option<&Record> {
    entries.iter().rev().find_map(|entry| match &entry.event {
        Event::Record(record) => Some(&**record),
        _ => None,
    })
}

/// Takes in segments that were closed just before a crash, when the record did
/// not say so yet. Returns whether there were any.
fn join_segments(
    cx: &Shared,
    uid: TerminalUid,
    folder: &Path,
    key: &Key,
    meta: &mut Meta,
) -> Result<bool> {
    let mut joined = false;
    for index in meta::segments(folder).map_err(Error::io("a terminal's folder"))? {
        if index < meta.next {
            continue;
        }
        joined = true;
        meta.next = index + 1;
        match meta::read_segment(folder, key, uid, index).and_then(|plain| {
            let segment = Segment::decode(&plain)?;
            Ok((digest(&plain), segment))
        }) {
            Ok((digest, segment)) => {
                let head = segment.head();
                if meta.seq == 0 {
                    meta.first = head.first.at;
                }
                (meta.at, meta.seq) = (head.last.at, head.last.seq);
                meta.digest = Some(digest);
                let record = segment
                    .entries()
                    .next()
                    .and_then(|entry| match entry.ok()?.event {
                        Some(Event::Record(record)) => Some(*record),
                        _ => None,
                    });
                meta.record = record.unwrap_or_default();
            }
            Err(Error::Io { what, source }) => return Err(Error::Io { what, source }),
            Err(_) => cx.damaged(uid, Some(index)),
        }
    }
    Ok(joined)
}

/// What a crash left of the unfinished segment.
fn read_live(
    cx: &Shared,
    uid: TerminalUid,
    path: &Path,
    key: &Key,
    meta: &Meta,
) -> Result<Option<Content>> {
    const WHAT: &str = "the unfinished segment";
    let bytes = match live::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::io(WHAT)(error)),
    };
    match Content::read(key, uid, &bytes) {
        Ok(content) if content.start.index >= meta.next => return Ok(Some(content)),
        // It is a segment already, or its first append never became whole; then
        // the terminal has no entry in it.
        Ok(_) | Err(yebisu_recall::Error::Truncated(_)) => {}
        // A crash of the host can leave a file its length and not its content.
        Err(_) if bytes.iter().all(|byte| *byte == 0) => {}
        Err(_) => {
            set_aside(cx, uid, path, meta.next);
            return Ok(None);
        }
    }
    disk::remove(path).map_err(Error::io(WHAT))?;
    Ok(None)
}

/// Keeps a file that cannot be read, out of the way.
pub(super) fn set_aside(cx: &Shared, uid: TerminalUid, path: &Path, index: u32) {
    cx.damaged(uid, Some(index));
    // If even this fails, the next segment takes its place.
    let _ = fs::rename(path, path.with_extension(format!("{index}.damaged")));
}

/// The screen at the end of the last closed segment, if that reads.
fn last_shown(cx: &Shared, uid: TerminalUid, folder: &Path, key: &Key, meta: &Meta) -> Shown {
    let Record { cols, rows, .. } = meta.record;
    let blank = || Shown::new(cols.max(1), rows.max(1));
    let Some(index) = meta
        .next
        .checked_sub(1)
        .filter(|index| *index >= meta.kept_from)
    else {
        return blank();
    };
    match meta::read_segment(folder, key, uid, index).and_then(|plain| Ok(Segment::decode(&plain)?))
    {
        Ok(segment) => {
            let entries = segment.entries().map_while(|entry| entry.ok()?.known());
            Shown::after(&entries.collect::<Vec<_>>())
        }
        Err(_) => {
            cx.damaged(uid, Some(index));
            blank()
        }
    }
}
