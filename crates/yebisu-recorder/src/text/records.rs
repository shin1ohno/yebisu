//! Session records of Claude Code and Codex, as text beside that of the
//! terminals: masked lines in the same index files, each record a stream.

use super::{cache, slim};
use crate::{
    Error, Result,
    config::Exclude,
    import::{self, FactKind, Voice},
    store::{Cover, Store, TextInfo, Texts},
};
use std::{
    collections::{BTreeMap, HashSet},
    ops::ControlFlow,
};
use yebisu_recall::{
    extract::Line,
    index::Builder,
    model::{HostId, Moment, Origin, Record, TerminalUid},
};

/// Unsealed blocks that are kept while a file is rewritten.
const CACHE: usize = 4 << 20;
/// Bytes of text in one file. The merge makes larger ones.
const FULL: u64 = 16 << 20;

/// Takes in what an import reads.
pub struct Receiver<'a> {
    store: &'a Store,
    exclude: &'a Exclude,
    /// Lines that are in no file yet, and whose they are.
    builder: Builder,
    pending: BTreeMap<TerminalUid, Pending>,
    /// What is void from a place on, whatever the files say.
    void: Vec<(TerminalUid, u64)>,
    now: Option<TerminalUid>,
    span: Option<(Moment, Moment)>,
    /// Since then nothing was kept, so nothing may be said to be.
    trouble: Option<Error>,
}

struct Pending {
    record: Record,
    bytes: Option<(u64, u64)>,
}

impl<'a> Receiver<'a> {
    pub fn new(store: &'a Store, exclude: &'a Exclude) -> Result<Self> {
        Ok(Self {
            store,
            exclude,
            builder: Builder::new()?,
            pending: BTreeMap::new(),
            void: Vec::new(),
            now: None,
            span: None,
            trouble: None,
        })
    }

    fn write(&mut self) -> Result<()> {
        if let Some(error) = self.trouble.take() {
            return Err(error);
        }
        let texts = self.store.texts();
        for (uid, from) in std::mem::take(&mut self.void) {
            remove(&texts, uid, from)?;
        }
        let pending = std::mem::take(&mut self.pending);
        let builder = std::mem::replace(&mut self.builder, Builder::new()?);
        let Some(span) = self.span.take() else {
            return Ok(());
        };
        // One that was forgotten just now would keep out all the others. The import
        // hears of it before the next pass and does not read it again.
        let forgotten: Vec<TerminalUid> = pending
            .keys()
            .copied()
            .filter(|uid| texts.is_forgotten(*uid))
            .collect();
        let covers = pending
            .into_iter()
            .filter(|(uid, one)| one.bytes.is_some() && !forgotten.contains(uid))
            .map(|(uid, one)| Cover {
                bytes: one.bytes,
                record: Some(Box::new(slim(&one.record))),
                ..Cover::new(uid)
            });
        let covers: Vec<Cover> = covers.collect();
        if covers.is_empty() {
            return Ok(());
        }
        let mut content = builder.finish()?;
        if !forgotten.is_empty() {
            let index = yebisu_recall::index::IndexFile::open(content)?;
            let rest =
                yebisu_recall::index::rewrite(&[index], |one| !forgotten.contains(&one.uid))?;
            content = rest.unwrap_or_default();
        }
        texts.put(span, covers, &content, Vec::new()).map(drop)
    }

    fn origin(&self, uid: TerminalUid) -> Origin {
        let pending = self.pending.get(&uid);
        pending.map(|one| one.record.origin).unwrap_or_default()
    }

    fn push(&mut self, line: &Line) {
        let uid = line.place.uid;
        let origin = self.origin(uid);
        if self.trouble.is_some() {
            return;
        }
        if let Err(error) = self.builder.push(origin, line) {
            self.trouble = Some(error.into());
            return;
        }
        let (at, seq) = (line.place.at, line.place.seq);
        let span = self.span.get_or_insert((at, at));
        *span = (span.0.min(at), span.1.max(at));
        if let Some(pending) = self.pending.get_mut(&uid) {
            let bytes = pending.bytes.get_or_insert((seq, seq));
            *bytes = (bytes.0.min(seq), bytes.1.max(seq));
        }
    }

    /// Writes a file when there is enough for one. A crash before the import
    /// knows it brings the same lines again, and what they replace is void then.
    fn make_room(&mut self) {
        if self.trouble.is_none() && self.builder.text_bytes() >= FULL {
            let now = self.now.and_then(|uid| {
                let record = self.pending.get(&uid)?.record.clone();
                Some((uid, record))
            });
            self.trouble = self.write().err();
            if let Some((uid, record)) = now {
                // It goes on.
                let bytes = None;
                self.pending.insert(uid, Pending { record, bytes });
            }
        }
    }
}

impl import::Sink for Receiver<'_> {
    fn wants(&mut self, record: &Record, directory: Option<&str>) -> bool {
        if !is_wanted(self.exclude, record, directory) {
            return false;
        }
        let host = self.store.root().host();
        let above = record.parent.as_deref();
        !above.is_some_and(|above| {
            let session = session(host, record.origin, above);
            self.store.is_forgotten(session)
        })
    }

    fn begin(&mut self, uid: TerminalUid, record: &Record, from: u64) {
        if self.pending.contains_key(&uid) && self.trouble.is_none() {
            // What it says now may be void of what waits here.
            self.trouble = self.write().err();
        }
        self.now = Some(uid);
        self.void.push((uid, from));
        let (record, bytes) = (record.clone(), None);
        self.pending.insert(uid, Pending { record, bytes });
    }

    fn record(&mut self, uid: TerminalUid, record: &Record) {
        if let Some(pending) = self.pending.get_mut(&uid) {
            pending.record = record.clone();
        }
    }

    fn line(&mut self, _: Voice, line: Line) {
        self.push(&line);
        self.make_room();
    }

    fn fact(&mut self, fact: import::Fact) {
        let FactKind::Unread { bytes } = fact.kind else {
            return;
        };
        // Whoever reads the record as text sees the hole where it is.
        let how_much = bytes.map_or_else(|| "a part".to_owned(), |bytes| format!("{bytes} bytes"));
        self.push(&Line {
            place: fact.place,
            until: fact.place.at,
            text: format!("[{how_much} of this record could not be read]"),
            joins_next: false,
        });
    }

    /// The report reads them anew, for it cannot wait for the next import.
    fn takes_facts(&self) -> bool {
        false
    }

    fn forget(&mut self, uid: TerminalUid) {
        if self.pending.contains_key(&uid) && self.trouble.is_none() {
            self.trouble = self.write().err();
        }
        self.void.push((uid, 0));
    }

    fn keep(&mut self) -> std::io::Result<()> {
        self.write().map_err(|error| match error {
            Error::Io { source, .. } => source,
            error => std::io::Error::other(error),
        })
    }
}

/// Whether the settings let a record in. Of one whose directory nobody knows
/// nobody can say that it is not an excluded one.
pub fn is_wanted(exclude: &Exclude, record: &Record, directory: Option<&str>) -> bool {
    let is_known = directory.is_some() || exclude.directories.is_empty();
    is_known && !exclude.applies(record, directory.unwrap_or_default())
}

/// Takes the text of a record from the place `from` on out of every file.
fn remove(texts: &Texts<'_>, uid: TerminalUid, from: u64) -> Result<()> {
    let is_void =
        |cover: &Cover| cover.uid == uid && cover.bytes.is_some_and(|(_, last)| last >= from);
    for info in texts.list()? {
        if info.covers.iter().any(is_void) {
            cut(texts, info, uid, from)?;
        }
    }
    Ok(())
}

fn cut(texts: &Texts<'_>, info: TextInfo, uid: TerminalUid, from: u64) -> Result<()> {
    let (_, index) = texts.open(info.id, &cache(CACHE))?;
    let mut builder = Builder::new()?;
    let mut last = None;
    for stream in index.streams() {
        let mut pushed = Ok(());
        index.lines(stream.uid, Moment(0), Moment(u64::MAX), |line| {
            if stream.uid == uid {
                if line.place.seq >= from {
                    return ControlFlow::Break(());
                }
                last = Some(line.place.seq);
            }
            pushed = builder.push(stream.origin, &line);
            match pushed {
                Ok(()) => ControlFlow::Continue(()),
                Err(_) => ControlFlow::Break(()),
            }
        })?;
        pushed?;
    }
    let mut covers = info.covers;
    covers.retain_mut(|cover| {
        if cover.uid != uid {
            return true;
        }
        cover.bytes = cover
            .bytes
            .zip(last)
            .map(|((first, _), last)| (first, last));
        cover.bytes.is_some()
    });
    if covers.is_empty() {
        return texts.remove(info.id);
    }
    let content = builder.finish()?;
    texts.put((info.from, info.to), covers, &content, vec![info.id])?;
    Ok(())
}

/// Stands for a session in the list of what was forgotten: files that come
/// later, of its sub-agents and tools, name it by its address alone.
pub(crate) fn session(host: HostId, origin: Origin, address: &str) -> TerminalUid {
    let source = match origin {
        Origin::CodexRecord => "codex_record_session",
        _ => "claude_record_session",
    };
    TerminalUid::new(host, source, address, Moment(0))
}

/// Forgets a terminal or a session record with `forget`, and with a session its
/// sub-agents and tool outputs. False when nothing of it was left.
pub fn forget(
    store: &Store,
    uid: TerminalUid,
    forget: fn(&Store, TerminalUid) -> Result<bool>,
) -> Result<bool> {
    let infos = store.texts().list()?;
    let covers = || infos.iter().flat_map(|info| &info.covers);
    let record = covers().filter(|cover| cover.uid == uid && cover.bytes.is_some());
    let record = record
        .filter_map(|cover| cover.record.as_deref())
        .next_back();
    let mut below = HashSet::new();
    if let Some(record) = record {
        let mut above = vec![record.address.clone()];
        while let Some(address) = above.pop() {
            store.bar(session(store.root().host(), record.origin, &address))?;
            for cover in covers() {
                let Some(one) = cover.record.as_deref() else {
                    continue;
                };
                let is_child = one.origin == record.origin && one.parent.as_ref() == Some(&address);
                if is_child && cover.uid != uid && below.insert(cover.uid) {
                    above.push(one.address.clone());
                }
            }
        }
    }
    let forgotten = forget(store, uid);
    for uid in below {
        forget(store, uid)?;
    }
    forgotten
}

#[cfg(test)]
#[path = "records_tests.rs"]
mod tests;
