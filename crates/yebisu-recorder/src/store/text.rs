//! Search index files. What is in them is made and read by `yebisu_recall`'s
//! index; here they are sealed, listed for the iPad, kept for their time, and
//! rewritten when a terminal is forgotten.
//!
//! A file is `head as JSON, content`, sealed as a whole with the recorder's key.
//! The head names every terminal whose text is in the content.

use super::{Shared, Store, disk, lock};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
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

/// Makes index files out of segments. The daemon has one once the index exists.
pub trait TextSink: Send {
    /// Takes in a segment that was closed. Every segment comes at least once: one
    /// that no file covers comes again after a restart.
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

    /// Stores a file, and removes those it replaces. Returns its identity.
    pub fn put(
        &self,
        (from, to): (Moment, Moment),
        covers: Vec<Cover>,
        content: &[u8],
        replaces: Vec<u64>,
    ) -> Result<u64> {
        // Nobody else adds a file until this one is listed, so that no number
        // is used twice.
        let mut catalog = self.cx.catalog();
        let info = TextInfo {
            id: catalog.listing().next_number(),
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
        disk::replace(
            &*self.cx.disk,
            &self.cx.root.texts().join(info.name()),
            &sealed,
        )
        .map_err(Error::io("an index file"))?;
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
        catalog.change([added].into_iter().chain(gone));
        drop(catalog);
        for id in info.replaces {
            // A start removes it if this does not.
            let _ = self.remove_file(id);
        }
        Ok(info.id)
    }

    /// Every file's head, the oldest first.
    pub fn list(&self) -> Result<Vec<TextInfo>> {
        let mut found = Vec::new();
        for (id, _) in files(&self.cx.root.texts())? {
            found.push(TextFile::open(&self.cx.root, id)?.info);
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

    pub(super) fn remove(&self, id: u64) -> Result<()> {
        self.remove_file(id)?;
        self.cx
            .catalog()
            .change([Change::Gone(FileName::Index { id })]);
        Ok(())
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
    /// Segments that were given to the sink since the start.
    given: HashSet<(TerminalUid, u32)>,
}

impl Store {
    /// Gives the store the one who makes index files.
    pub fn set_text_sink(&self, sink: Box<dyn TextSink>) {
        lock(&self.text).sink = Some(sink);
    }

    /// Gives closed segments that are in no index file yet to the sink, at most
    /// `most` of them. Returns how many it took.
    pub fn feed_text(&self, most: usize) -> Result<usize> {
        let mut feed = lock(&self.text);
        let Feed { sink, given } = &mut *feed;
        let Some(sink) = sink else {
            return Ok(0);
        };
        if given.is_empty() {
            for info in self.texts().list()? {
                for cover in info.covers {
                    let (first, last) = cover.segments.unwrap_or((1, 0));
                    given.extend((first..=last).map(|index| (cover.uid, index)));
                }
            }
        }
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
                .take(most)
                .collect()
        };
        let mut taken = 0;
        for (uid, index) in segments {
            match self.segment(uid, index) {
                Ok(segment) => sink.closed(&segment, &self.texts())?,
                // Removed or forgotten in the meantime, or damaged, which the
                // journal says.
                Err(_) => {
                    given.insert((uid, index));
                    continue;
                }
            }
            given.insert((uid, index));
            taken += 1;
        }
        Ok(taken)
    }

    fn segment(&self, uid: TerminalUid, index: u32) -> Result<Segment> {
        let folder = self.cx.root.terminal(uid);
        let key = super::meta::load_key(&folder, self.cx.root.key(), uid)?;
        let key = key.ok_or_else(super::no_such_terminal)?;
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
    pub(super) fn forget_text(&self, uid: TerminalUid) -> Result<bool> {
        let mut found = false;
        // Waits for a segment of this terminal that is being taken in.
        let mut feed = lock(&self.text);
        for (id, _) in files(&self.cx.root.texts())? {
            let Ok(file) = TextFile::open(&self.cx.root, id) else {
                // One that does not open cannot be shown to be free of it.
                self.texts().remove(id)?;
                continue;
            };
            let mut info = file.info.clone();
            if !info.covers.iter().any(|cover| cover.uid == uid) {
                continue;
            }
            found = true;
            let content = file.read(0, usize::try_from(file.len()).unwrap_or(usize::MAX))?;
            let rest = match &mut feed.sink {
                Some(sink) => sink.without(uid, &content)?,
                None => None,
            };
            match rest {
                Some(rest) => {
                    info.covers.retain(|cover| cover.uid != uid);
                    self.texts()
                        .put((info.from, info.to), info.covers, &rest, vec![id])?;
                    self.texts().remove_file(id)?;
                }
                None => self.texts().remove(id)?,
            }
        }
        Ok(found)
    }

    /// Removes files whose text went into another one, and lists those that a
    /// crash kept out of the list.
    pub(super) fn tidy_texts(&self) -> Result<()> {
        let texts = self.texts();
        let mut infos = Vec::new();
        for (id, _) in files(&self.cx.root.texts())? {
            // A damaged one is no reason not to record.
            infos.extend(TextFile::open(&self.cx.root, id).ok());
        }
        let replaced: HashSet<u64> = infos
            .iter()
            .flat_map(|file| file.info.replaces.clone())
            .collect();
        let listed: HashSet<u64> = {
            let catalog = self.cx.catalog();
            let ids = catalog
                .listing()
                .files()
                .filter_map(|file| match file.name {
                    FileName::Index { id } => Some(id),
                    FileName::Segment { .. } => None,
                });
            ids.collect()
        };
        for file in infos {
            let id = file.info.id;
            if replaced.contains(&id) {
                texts.remove(id)?;
            } else if !listed.contains(&id) {
                let content = texts.read(id)?;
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
