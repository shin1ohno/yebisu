//! A terminal as an earlier run of the recorder left it, after a stop as after a
//! crash at any point.

use super::Tape;
use crate::{
    Error, Result,
    journal::Fact,
    mask::RULES,
    store::{
        Shared, aside, disk,
        live::{self, Content, Live, Start},
        meta::{self, Meta},
        shown::Shown,
    },
};
use std::{io, path::Path};
use yebisu_recall::{
    model::{Entry, Event, GapCause, Record, TerminalUid},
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
            None => last_shown(uid, &folder, &key, &meta).unwrap_or_else(|index| {
                cx.damaged(uid, Some(index));
                blank(&meta)
            }),
        };
        if let Some(record) = content
            .as_ref()
            .and_then(|content| last_record(&content.entries))
        {
            stale |= meta.record != *record;
            meta.record = record.clone();
        }
        for entry in content.iter().flat_map(|content| &content.entries) {
            meta.stands.note(&entry.event);
        }
        let live = content
            .map(|content| Live::resume(&path, content))
            .transpose()?;
        let mut tape = Self::with(cx, uid, folder, key, meta, shown);
        tape.at_home = true;
        tape.meta_stale = stale;
        tape.live = live;
        let entries = tape.cursor().seq;
        tape.heard.recall(cx.claim(uid), entries);
        tape.recall_looks();
        if tape.live.as_ref().is_some_and(|live| live.waiting() > 0) {
            // What was read of a damaged file. Until it is saved, a start finds the
            // damaged one again.
            let _ = tape.try_to(cx, Self::save);
        }
        // Many are loaded at once, and most of them stay quiet.
        tape.shown.rest();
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
                for entry in segment.entries().map_while(Result::ok) {
                    entry.event.iter().for_each(|event| meta.stands.note(event));
                }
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
            aside::copy_live(cx, uid, meta.next);
            let folder = cx.root.terminal(uid);
            let content = salvage(uid, &folder, key, meta, &bytes);
            if let Some(content) = content.filter(|content| content.start.index >= meta.next) {
                note_gaps(cx, uid, &content);
                return Ok(Some(content));
            }
        }
    }
    disk::remove(path).map_err(Error::io(WHAT))?;
    Ok(None)
}

/// What can be read of a damaged unfinished segment.
pub(in crate::store) fn salvage(
    uid: TerminalUid,
    folder: &Path,
    key: &Key,
    meta: &Meta,
    bytes: &[u8],
) -> Option<Content> {
    let before = || {
        let mut shown = last_shown(uid, folder, key, meta).unwrap_or_else(|_| blank(meta));
        let (cols, rows) = shown.size();
        let start = Start {
            index: meta.next,
            at: meta.at,
            seq: meta.seq,
            previous: meta.digest,
            rules: RULES.to_owned(),
            placed: true,
        };
        let opening = vec![
            Event::Record(Box::new(meta.record.clone())),
            Event::Size { cols, rows },
            shown.keyframe(),
        ];
        (start, opening)
    };
    // Another key or a newer version: nothing in it is ours to read.
    Content::salvage(key, uid, bytes, before).ok().flatten()
}

/// Says in the journal what the damage cost.
pub(super) fn note_gaps(cx: &Shared, uid: TerminalUid, content: &Content) {
    for entry in &content.entries {
        if let Event::Gap(gap) = entry.event
            && gap.cause == GapCause::Unexplained
        {
            cx.note(Fact::Loss { uid, gap });
        }
    }
}

fn blank(meta: &Meta) -> Shown {
    let Record { cols, rows, .. } = meta.record;
    Shown::new(cols.max(1), rows.max(1))
}

/// The screen at the end of the last closed segment. The error is the number of
/// one that does not read.
fn last_shown(uid: TerminalUid, folder: &Path, key: &Key, meta: &Meta) -> Result<Shown, u32> {
    let Some(index) = meta
        .next
        .checked_sub(1)
        .filter(|index| *index >= meta.kept_from)
    else {
        return Ok(blank(meta));
    };
    let plain = meta::read_segment(folder, key, uid, index).map_err(|_| index)?;
    let segment = Segment::decode(&plain).map_err(|_| index)?;
    let entries = segment.entries().map_while(|entry| entry.ok()?.known());
    Ok(Shown::after(&entries.collect::<Vec<_>>()))
}
