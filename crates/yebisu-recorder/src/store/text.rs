//! Search index files. What is in them is made and read by `yebisu_recall`'s
//! index; here they are sealed, listed for the iPad, kept for their time, and
//! rewritten when a terminal is forgotten.
//!
//! A file is `head as JSON, content`, sealed as a whole with the recorder's key.
//! The head names every terminal whose text is in the content.

use super::{Shared, Store, disk, lock};
use crate::{Error, Result, journal::Fact};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
};
use yebisu_recall::{
    Error as Damage,
    codec::{Reader, Writer},
    model::{Moment, TerminalUid},
    sealed::{Opened, seal},
    segment::{Segment, digest},
    sync::{Change, FileInfo, FileName},
};

/// Bytes of the head as JSON: a merged file can name every terminal of a year.
const MAX_HEAD: usize = 16 << 20;
/// Bytes of one index file.
const MAX_CONTENT: usize = 1 << 30;
/// How long a segment that the sink refused waits, at first and at most.
const PAUSE: u64 = 60 * 1000;
const MAX_PAUSE: u64 = 60 * PAUSE;

/// Makes index files out of segments. The daemon has one once the index exists.
pub trait TextSink: Send {
    /// Takes in a segment that was closed. Every segment comes at least once: one
    /// that no file covers comes again after a restart, and one that was refused
    /// with an error comes again after a while. Its replay is kept until then.
    fn closed(&mut self, segment: &Segment, texts: &Texts<'_>) -> Result<()>;

    /// The content of a file without the text of a terminal; `None` when nothing
    /// else is in it.
    fn without(&mut self, uid: TerminalUid, content: &[u8]) -> Result<Option<Vec<u8>>>;
}

/// A terminal whose text is in a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cover {
    pub uid: TerminalUid,
    /// The first and the last segment it was made from; `None` for text that
    /// came from elsewhere.
    pub segments: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextInfo {
    pub id: u64,
    pub from: Moment,
    pub to: Moment,
    pub covers: Vec<Cover>,
    /// Files whose text is in this one now.
    pub replaces: Vec<u64>,
}

impl TextInfo {
    fn name(&self) -> String {
        format!("{}-{}-{}.idx", self.from.0, self.to.0, self.id)
    }
}

/// The index files of a running recorder.
#[derive(Clone, Copy)]
pub struct Texts<'a> {
    cx: &'a Shared,
}

impl<'a> Texts<'a> {
    pub(super) fn new(cx: &'a Shared) -> Self {
        Self { cx }
    }

    /// Stores a file, and removes those it replaces. Returns its identity. Text of
    /// a terminal that was forgotten in the meantime is not stored.
    pub fn put(
        &self,
        (from, to): (Moment, Moment),
        covers: Vec<Cover>,
        content: &[u8],
        replaces: Vec<u64>,
    ) -> Result<u64> {
        // One at a time, so that no number is used twice. The list itself is free
        // while the disk works: whoever closes a segment waits for it.
        let _one = self.cx.putting();
        let info = TextInfo {
            id: self.cx.catalog().listing().next_number(),
            from,
            to,
            covers,
            replaces,
        };
        let head = serde_json::to_vec(&info).map_err(|_| Damage::Invalid("index file"))?;
        if head.len() > MAX_HEAD || content.len() > MAX_CONTENT {
            return Err(Damage::Invalid("size of an index file").into());
        }
        let mut plain = Vec::with_capacity(head.len() + content.len() + 8);
        plain.bytes(&head);
        plain.extend_from_slice(content);
        let sealed = seal(self.cx.root.key(), &label(info.id), &plain)?;
        drop(plain);
        let path = self.cx.root.texts().join(info.name());
        disk::replace(&*self.cx.disk, &path, &sealed).map_err(Error::io("an index file"))?;
        drop(sealed);
        let gone = info
            .replaces
            .iter()
            .map(|id| Change::Gone(FileName::Index { id: *id }));
        let added = Change::Added(FileInfo {
            name: FileName::Index { id: info.id },
            len: content.len() as u64,
            sha256: digest(content),
            from,
            to,
        });
        let mut catalog = self.cx.catalog();
        let mut covers = info.covers.iter();
        if covers.any(|cover| catalog.listing().is_forgotten(cover.uid)) {
            drop(catalog);
            disk::remove(&path).map_err(Error::io("an index file"))?;
            return Err(Error::NoSuchTerminal);
        }
        catalog.change([added].into_iter().chain(gone));
        drop(catalog);
        for id in info.replaces {
            // A start removes it if this does not.
            let _ = self.remove_file(id);
        }
        Ok(info.id)
    }

    /// The head of every file that reads, the oldest first.
    pub fn list(&self) -> Result<Vec<TextInfo>> {
        let mut found = Vec::new();
        for (id, _) in files(&self.cx.root.texts())? {
            // One that does not read must not stop the others; `verify` says it.
            found.extend(TextFile::open(&self.cx.root, id).map(|file| file.info).ok());
        }
        found.sort_by_key(|info| (info.to, info.id));
        Ok(found)
    }

    pub fn read(&self, id: u64) -> Result<Vec<u8>> {
        let file = TextFile::open(&self.cx.root, id)?;
        file.read(0, usize::try_from(file.len()).unwrap_or(usize::MAX))
    }

    pub(super) fn has(&self, id: u64) -> bool {
        path(&self.cx.root.texts(), id).is_ok_and(|path| path.is_some())
    }

    /// The list first: a file that is listed and missing was lost.
    pub(super) fn remove(&self, id: u64) -> Result<()> {
        self.cx
            .catalog()
            .change([Change::Gone(FileName::Index { id })]);
        self.remove_file(id)
    }

    fn remove_file(&self, id: u64) -> Result<()> {
        match path(&self.cx.root.texts(), id)? {
            Some(path) => disk::remove(&path).map_err(Error::io("an index file")),
            None => Ok(()),
        }
    }
}

fn label(id: u64) -> String {
    format!("text {id}")
}

fn files(folder: &Path) -> Result<Vec<(u64, PathBuf)>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::io("the index files")(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let path = entry.map_err(Error::io("the index files"))?.path();
        let id = path.file_name().and_then(|name| {
            name.to_str()?
                .strip_suffix(".idx")?
                .rsplit('-')
                .next()?
                .parse()
                .ok()
        });
        found.extend(id.map(|id| (id, path)));
    }
    Ok(found)
}

fn path(folder: &Path, id: u64) -> Result<Option<PathBuf>> {
    let mut files = files(folder)?.into_iter();
    Ok(files.find(|(of, _)| *of == id).map(|(_, path)| path))
}

/// An index file, open for reading any part of its content.
pub(super) struct TextFile {
    pub info: TextInfo,
    path: PathBuf,
    file: Opened<File>,
    start: u64,
}

impl TextFile {
    pub fn open(root: &super::root::Root, id: u64) -> Result<Self> {
        const WHAT: &str = "an index file";
        let path =
            path(&root.texts(), id)?.ok_or_else(|| Error::io(WHAT)(ErrorKind::NotFound.into()))?;
        let file = File::open(&path).map_err(Error::io(WHAT))?;
        let file = Opened::open(root.key(), &label(id), file)?;
        let some = file.len().min((MAX_HEAD + 8) as u64);
        // Most heads are small.
        let first = file.read_at(0, usize::try_from(some.min(64 << 10)).unwrap_or(0))?;
        let mut from = Reader::new(&first);
        let whole;
        if from.bytes(MAX_HEAD, "index file").is_err() {
            whole = file.read_at(0, usize::try_from(some).unwrap_or(0))?;
            from = Reader::new(&whole);
        } else {
            from = Reader::new(&first);
        }
        let before = from.remaining();
        let head = from.bytes(MAX_HEAD, "index file")?;
        let info = serde_json::from_slice(head).map_err(|_| Damage::Invalid("index file"))?;
        let start = (before - from.remaining()) as u64;
        Ok(Self {
            info,
            path,
            file,
            start,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Bytes of the content.
    pub fn len(&self) -> u64 {
        self.file.len() - self.start
    }

    pub fn read(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let offset = offset
            .checked_add(self.start)
            .ok_or(Damage::Truncated("index file"))?;
        Ok(self.file.read_at(offset, len)?)
    }
}

/// How far the text of the segments has come.
#[derive(Default)]
pub(super) struct Feed {
    sink: Option<Box<dyn TextSink>>,
    /// Segments that are in a file or were given to the sink; `None` until the
    /// files were looked through.
    given: Option<HashSet<(TerminalUid, u32)>>,
    /// Segments that the sink refused.
    refused: HashMap<(TerminalUid, u32), Refused>,
    /// Segments that do not read, so that nobody waits for their text.
    pub(super) unreadable: HashSet<(TerminalUid, u32)>,
}

/// When to try a segment again.
#[derive(Clone, Copy)]
struct Refused {
    again: Moment,
    pause: u64,
}

impl Feed {
    pub(super) fn has_sink(&self) -> bool {
        self.sink.is_some()
    }
}

impl Store {
    /// Gives the store the one who makes index files, before [`Self::compare`]:
    /// without one, whole files go with the text of a forgotten terminal.
    pub fn set_text_sink(&self, sink: Box<dyn TextSink>) {
        lock(&self.text).sink = Some(sink);
    }

    /// The segments whose text is in a file.
    pub(super) fn covered(&self) -> Result<HashSet<(TerminalUid, u32)>> {
        let mut covered = HashSet::new();
        for info in self.texts().list()? {
            for cover in info.covers {
                let (first, last) = cover.segments.unwrap_or((1, 0));
                covered.extend((first..=last).map(|index| (cover.uid, index)));
            }
        }
        Ok(covered)
    }

    /// Gives closed segments that are in no index file yet to the sink, at most
    /// `most` of them. Returns how many it took. One that it refuses waits while
    /// the others go on; the first refusal is the error.
    pub fn feed_text(&self, most: usize) -> Result<usize> {
        let mut feed = lock(&self.text);
        let Feed {
            sink,
            given,
            refused,
            unreadable,
        } = &mut *feed;
        let Some(sink) = sink else {
            return Ok(0);
        };
        let given = match given {
            Some(given) => given,
            None => given.insert(self.covered()?),
        };
        let now = self.cx.steady();
        let segments: Vec<(TerminalUid, u32)> = {
            let catalog = self.cx.catalog();
            let files = catalog
                .listing()
                .files()
                .filter_map(|file| match file.name {
                    FileName::Segment { uid, index } => Some((uid, index)),
                    FileName::Index { .. } => None,
                });
            files
                .filter(|segment| !given.contains(segment))
                .filter(|segment| refused.get(segment).is_none_or(|one| one.again <= now))
                .take(most)
                .collect()
        };
        let mut taken = 0;
        let mut trouble = None;
        for name in segments {
            let (uid, index) = name;
            let segment = match self.segment(uid, index) {
                Ok(segment) => segment,
                // Removed or forgotten in the meantime, or damaged.
                Err(error) => {
                    if matches!(error, Error::Recall(_)) {
                        self.cx.damaged(uid, Some(index));
                    }
                    given.insert(name);
                    unreadable.insert(name);
                    continue;
                }
            };
            if let Err(error) = sink.closed(&segment, &self.texts()) {
                let before = refused.get(&name).map_or(PAUSE / 2, |one| one.pause);
                let pause = (before * 2).min(MAX_PAUSE);
                let again = now.plus(pause);
                refused.insert(name, Refused { again, pause });
                trouble.get_or_insert(error);
                continue;
            }
            given.insert(name);
            refused.remove(&name);
            taken += 1;
        }
        trouble.map_or(Ok(taken), Err)
    }

    fn segment(&self, uid: TerminalUid, index: u32) -> Result<Segment> {
        let folder = self.cx.root.terminal(uid);
        let key = super::meta::load_key(&folder, self.cx.root.key(), uid)?;
        let key = key.ok_or(Error::NoSuchTerminal)?;
        let plain = super::meta::read_segment(&folder, &key, uid, index)?;
        Ok(Segment::decode(&plain)?)
    }

    pub(super) fn has_text(&self, uid: TerminalUid) -> Result<bool> {
        let infos = self.texts().list()?;
        Ok(infos
            .iter()
            .flat_map(|info| &info.covers)
            .any(|cover| cover.uid == uid))
    }

    /// Takes the text of a terminal out of every file. Without anybody who can
    /// rewrite a file, the file goes: nothing of a forgotten terminal may stay.
    /// What fails keeps no other file from being cleaned.
    pub(super) fn forget_text(&self, uid: TerminalUid) -> Result<bool> {
        let mut found = false;
        let mut trouble = None;
        // Waits for a segment of this terminal that is being taken in.
        let mut feed = lock(&self.text);
        for (id, _) in files(&self.cx.root.texts())? {
            match self.forget_text_in(&mut feed, uid, id) {
                Ok(had) => found |= had,
                Err(error) => drop(trouble.get_or_insert(error)),
            }
        }
        trouble.map_or(Ok(found), Err)
    }

    fn forget_text_in(&self, feed: &mut Feed, uid: TerminalUid, id: u64) -> Result<bool> {
        let file = match TextFile::open(&self.cx.root, id) {
            Ok(file) => file,
            // One that does not open cannot be shown to be free of it.
            Err(Error::Recall(_)) => {
                self.cx.note(Fact::DamagedText { id });
                feed.given = None;
                return self.texts().remove(id).map(|()| false);
            }
            Err(error) => return Err(error),
        };
        let mut info = file.info.clone();
        if !info.covers.iter().any(|cover| cover.uid == uid) {
            return Ok(false);
        }
        // All of them at once, for none may be in the new file.
        let forgotten = lock(&self.forgotten).clone();
        let mut going: Vec<TerminalUid> = info.covers.iter().map(|cover| cover.uid).collect();
        going.retain(|of| *of == uid || forgotten.contains(of));
        going.sort_unstable();
        going.dedup();
        info.covers.retain(|cover| !going.contains(&cover.uid));
        let len = usize::try_from(file.len()).unwrap_or(usize::MAX);
        let rest = match (&mut feed.sink, file.read(0, len)) {
            (None, _) | (_, Err(Error::Recall(_))) => None,
            (_, Err(error)) => return Err(error),
            (Some(sink), Ok(content)) => {
                let mut rest = Some(content);
                for of in going {
                    rest = match rest.map(|content| sink.without(of, &content)) {
                        None => None,
                        // Damaged inside: it cannot be shown to be free of it.
                        Some(Err(Error::Recall(_))) => None,
                        Some(other) => other?,
                    };
                }
                rest
            }
        };
        match rest {
            Some(rest) => {
                self.texts()
                    .put((info.from, info.to), info.covers, &rest, vec![id])?;
                self.texts().remove_file(id)?;
            }
            None => {
                // What else was in it is made again from the segments there are.
                feed.given = None;
                self.texts().remove(id)?;
            }
        }
        Ok(true)
    }

    /// Removes files whose text went into another one, and lists those that a
    /// crash kept out of the list.
    pub(super) fn tidy_texts(&self) -> Result<()> {
        let texts = self.texts();
        let mut infos = Vec::new();
        for (id, _) in files(&self.cx.root.texts())? {
            match TextFile::open(&self.cx.root, id) {
                Ok(file) => infos.push(file),
                // A damaged one is no reason not to record.
                Err(_) => drop(self.cx.note(Fact::DamagedText { id })),
            }
        }
        let replaced: HashSet<u64> = infos
            .iter()
            .flat_map(|file| file.info.replaces.clone())
            .collect();
        let forgotten = lock(&self.forgotten).clone();
        for file in infos {
            let id = file.info.id;
            let listed = self.cx.catalog().listing().has(&FileName::Index { id });
            // It is rewritten first, and listed then.
            let has_forgotten = || {
                let mut covers = file.info.covers.iter();
                covers.any(|cover| forgotten.contains(&cover.uid))
            };
            if replaced.contains(&id) {
                // One that stays is found by the next start.
                let _ = texts.remove(id);
            } else if !listed && !has_forgotten() {
                let Ok(content) = texts.read(id) else {
                    self.cx.note(Fact::DamagedText { id });
                    continue;
                };
                self.cx.catalog().added(FileInfo {
                    name: FileName::Index { id },
                    len: content.len() as u64,
                    sha256: digest(&content),
                    from: file.info.from,
                    to: file.info.to,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
