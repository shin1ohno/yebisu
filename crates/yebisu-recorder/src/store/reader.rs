//! Recordings as anybody with the recorder's key reads them, while a recorder
//! writes them or not.

use super::{
    Listing, Meta, aside, disk, heard,
    live::{self, Content},
    meta,
    root::Root,
    tape::load,
    text::{self, TextFile, TextInfo},
};
use crate::{
    Error, Result,
    journal::{self, Line},
};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, Metadata},
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use yebisu_recall::{
    model::{HostId, Moment, TerminalUid},
    sealed::{Key, Opened},
    segment::Segment,
    sync::FileName,
};

/// Every terminal that has a folder, in no order.
pub(super) fn folders(root: &Root) -> Result<Vec<TerminalUid>> {
    const WHAT: &str = "the recorded terminals";
    let entries = match fs::read_dir(root.terminals()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::io(WHAT)(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let name = entry.map_err(Error::io(WHAT))?.file_name();
        found.extend(
            name.to_str()
                .and_then(|name| name.parse::<TerminalUid>().ok()),
        );
    }
    Ok(found)
}

pub struct Reader {
    root: Root,
    listing: Listing,
    /// Which file `listing` was read from, and how long it was then.
    listed: Option<(u64, u64)>,
    /// The file read last: an iPad asks for one piece after the other.
    open: Option<(FileName, PathBuf, Piecewise)>,
}

enum Piecewise {
    Segment(Opened<File>),
    Text(TextFile),
}

/// A terminal's recording.
pub struct Recorded {
    pub uid: TerminalUid,
    pub meta: Meta,
    /// The numbers of the closed segments.
    pub segments: Vec<u32>,
    host: HostId,
    key: Key,
    folder: PathBuf,
}

/// An unfinished segment.
pub(super) struct Unfinished {
    pub index: u32,
    pub plain: Vec<u8>,
    /// Something in the file does not read.
    pub damaged: bool,
}

impl Recorded {
    /// A closed segment as it was built.
    pub fn segment(&self, index: u32) -> Result<Vec<u8>> {
        meta::read_segment(&self.folder, &self.key, self.uid, index)
    }

    /// The same, unpacked and checked.
    pub fn decoded(&self, index: u32) -> Result<Segment> {
        Ok(Segment::decode(&self.segment(index)?)?)
    }

    /// The numbers of the closed segments there are by now.
    pub fn segments_now(&self) -> Result<Vec<u32>> {
        meta::segments(&self.folder).map_err(Error::io("a terminal's folder"))
    }

    /// What is recorded after the closed segments, as a segment of its own, and
    /// its number. `None` when that is nothing, or a closed segment by now. Where
    /// the file is damaged there is a gap.
    pub fn unfinished(&self) -> Result<Option<(u32, Vec<u8>)>> {
        let found = self.read_unfinished()?;
        Ok(found.map(|found| (found.index, found.plain)))
    }

    pub(super) fn read_unfinished(&self) -> Result<Option<Unfinished>> {
        const WHAT: &str = "the unfinished segment";
        let bytes = match live::read(&live::path(&self.folder)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(Error::io(WHAT)(error)),
        };
        let mut damaged = false;
        let content = match Content::read(&self.key, self.uid, &bytes) {
            Ok(content) => content,
            // The recorder is writing its first append, or a crash cut it.
            Err(yebisu_recall::Error::Truncated(_)) => return Ok(None),
            Err(error) => {
                damaged = true;
                load::salvage(self.uid, &self.folder, &self.key, &self.meta, &bytes).ok_or(error)?
            }
        };
        let index = content.start.index;
        if self.folder.join(meta::segment_name(index)).exists() {
            return Ok(None);
        }
        let plain = content.build(self.uid, self.host)?.finish(1)?;
        Ok(Some(Unfinished {
            index,
            plain,
            damaged,
        }))
    }

    /// Bytes its files take.
    pub fn stored(&self) -> u64 {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        files
            .filter_map(|file| file.metadata().ok())
            .map(|found| found.len())
            .sum()
    }
}

impl Reader {
    pub fn new(root: Root) -> Self {
        Self {
            root,
            listing: Listing::default(),
            listed: None,
            open: None,
        }
    }

    pub fn root(&self) -> &Root {
        &self.root
    }

    pub fn journal(&self) -> Result<Vec<Line>> {
        journal::read(&self.root.file("journal"))
    }

    /// A terminal that has a folder; `None` when it was forgotten or never was.
    pub fn terminal(&self, uid: TerminalUid) -> Result<Option<Recorded>> {
        let folder = self.root.terminal(uid);
        if !folder.is_dir() {
            return Ok(None);
        }
        let Some(key) = meta::load_key(&folder, self.root.key(), uid)? else {
            return Ok(None);
        };
        Ok(Some(Recorded {
            uid,
            meta: Meta::load(&folder, &key, uid)?,
            segments: meta::segments(&folder).map_err(Error::io("a terminal's folder"))?,
            host: self.root.host(),
            key,
            folder,
        }))
    }

    /// Every terminal, the first recorded first, and those that do not read.
    pub fn terminals(&self) -> Result<(Vec<Recorded>, Vec<TerminalUid>)> {
        let (mut found, mut damaged) = (Vec::new(), Vec::new());
        for uid in folders(&self.root)? {
            match self.terminal(uid) {
                Ok(terminal) => found.extend(terminal),
                Err(_) => damaged.push(uid),
            }
        }
        found.sort_by_key(|terminal| (terminal.meta.first, terminal.uid));
        Ok((found, damaged))
    }

    /// The terminal a person means: by its address, `session:address`, name, or
    /// the start of its identity. One that runs goes before those that ended.
    pub fn find(&self, text: &str) -> Result<TerminalUid> {
        if let Ok(uid) = text.parse() {
            return Ok(uid);
        }
        let (terminals, damaged) = self.terminals()?;
        let named = |terminal: &&Recorded| {
            let record = &terminal.meta.record;
            record.address == text
                || record.name.as_deref() == Some(text)
                || text.split_once(':') == Some((record.session.as_str(), record.address.as_str()))
        };
        let begins =
            |terminal: &&Recorded| text.len() >= 4 && terminal.uid.to_string().starts_with(text);
        let mut found: Vec<&Recorded> = terminals.iter().filter(named).collect();
        if found.is_empty() {
            found = terminals.iter().filter(begins).collect();
        }
        if found.iter().any(|terminal| !terminal.meta.ended) {
            found.retain(|terminal| !terminal.meta.ended);
        }
        match found.as_slice() {
            [] => self.find_damaged(text, damaged),
            [one] => Ok(one.uid),
            several => {
                let mut why = "more than one terminal is meant; name one of these:".to_owned();
                for terminal in several.iter().rev().take(20) {
                    let record = &terminal.meta.record;
                    why.push_str(&format!(
                        "\n  {}  {}:{}  from {}",
                        terminal.uid,
                        record.session,
                        record.address,
                        crate::cli::time(terminal.meta.first),
                    ));
                }
                Err(Error::refused(why))
            }
        }
    }

    /// A terminal whose record does not read can still be forgotten.
    fn find_damaged(&self, text: &str, mut found: Vec<TerminalUid>) -> Result<TerminalUid> {
        found.extend(aside::all(&self.root)?.iter().map(|aside| aside.uid));
        // Of some only the text is left, and session records are nothing else.
        let texts = self.texts()?;
        found.extend(
            texts
                .iter()
                .flat_map(|info| &info.covers)
                .map(|cover| cover.uid),
        );
        found.retain(|uid| text.len() >= 4 && uid.to_string().starts_with(text));
        found.sort_unstable();
        found.dedup();
        match found.as_slice() {
            [one] => Ok(*one),
            _ => Err(Error::NoSuchTerminal),
        }
    }

    /// The list of files, read again if it has changed.
    pub fn listing(&mut self) -> Result<&Listing> {
        let path = self.root.file("changes");
        let stamp = |found: Metadata| (found.ino(), found.len());
        let now = fs::metadata(&path).ok().map(stamp);
        if now != self.listed || now.is_none() {
            self.listing = Listing::read(&path)?;
            self.listed = now;
        }
        Ok(&self.listing)
    }

    /// At most `len` bytes of a file from `offset`, as it was built; `None` when
    /// there is no such file, or the offset is behind its end.
    pub fn read(&mut self, name: &FileName, offset: u64, len: usize) -> Result<Option<Vec<u8>>> {
        let known = self.open.as_ref();
        // A forgotten terminal's file stays readable for whoever has it open.
        if known.is_none_or(|(of, path, _)| of != name || !path.exists()) {
            self.open = None;
            self.open = self.open_file(name)?;
        }
        let Some((_, _, file)) = &self.open else {
            return Ok(None);
        };
        let whole = match file {
            Piecewise::Segment(file) => file.len(),
            Piecewise::Text(file) => file.len(),
        };
        let Some(rest) = whole.checked_sub(offset) else {
            return Ok(None);
        };
        let len = usize::try_from(rest).unwrap_or(usize::MAX).min(len);
        let bytes = match file {
            Piecewise::Segment(file) => file.read_at(offset, len)?,
            Piecewise::Text(file) => file.read(offset, len)?,
        };
        Ok(Some(bytes))
    }

    fn open_file(&self, name: &FileName) -> Result<Option<(FileName, PathBuf, Piecewise)>> {
        let opened = match name {
            FileName::Segment { uid, index } => {
                let folder = self.root.terminal(*uid);
                let Some(key) = meta::load_key(&folder, self.root.key(), *uid)? else {
                    return Ok(None);
                };
                meta::open_segment(&folder, &key, *uid, *index).map(|file| {
                    let path = folder.join(meta::segment_name(*index));
                    (path, Piecewise::Segment(file))
                })
            }
            FileName::Index { id } => TextFile::open(&self.root, *id)
                .map(|file| (file.path().to_owned(), Piecewise::Text(file))),
        };
        match opened {
            Ok((path, file)) => Ok(Some((name.clone(), path, file))),
            Err(Error::Io { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Writes the segments of a terminal into a folder, in the clear, the
    /// unfinished one included. Returns how many there were.
    pub fn export(&self, uid: TerminalUid, to: &Path) -> Result<usize> {
        const WHAT: &str = "the exported recording";
        let terminal = self.terminal(uid)?.ok_or(Error::NoSuchTerminal)?;
        if !to.exists() {
            disk::new_folder(to).map_err(Error::io(WHAT))?;
        }
        let write = |index: u32, plain: &[u8]| {
            let path = to.join(meta::segment_name(index));
            disk::replace(&super::Plain, &path, plain).map_err(Error::io(WHAT))
        };
        for index in &terminal.segments {
            write(*index, &terminal.segment(*index)?)?;
        }
        let mut count = terminal.segments.len();
        if let Some((index, plain)) = terminal.unfinished()? {
            write(index, &plain)?;
            count += 1;
        }
        Ok(count)
    }

    /// The heads of all index files that read, the oldest first.
    pub fn texts(&self) -> Result<Vec<TextInfo>> {
        let mut texts = text::list(&self.root)?;
        // While files are put together the old ones are still there for a moment.
        let replaced = texts.iter().flat_map(|info| info.replaces.iter().copied());
        let replaced: HashSet<u64> = replaced.collect();
        texts.retain(|info| !replaced.contains(&info.id));
        Ok(texts)
    }

    /// Opens an index file.
    pub fn text(&self, id: u64) -> Result<TextFile> {
        TextFile::open(&self.root, id)
    }

    /// Bytes of what was put aside because it did not read.
    pub fn aside_bytes(&self) -> u64 {
        let asides = aside::all(&self.root).unwrap_or_default();
        asides.iter().map(aside::Aside::size).sum()
    }

    /// Until when each terminal was certainly heard: all it showed before is
    /// recorded or declared. After that nothing is known yet, whether the recorder
    /// still runs or not. Terminals that ended are not in it, nor any of which
    /// nothing was proven so far. The file is at most ten seconds old while a
    /// recorder runs.
    pub fn heard(&self) -> HashMap<TerminalUid, Moment> {
        heard::moments(&self.root.file(heard::NAME))
    }

    /// When the recorder last said that it lives.
    pub fn alive_at(&self) -> Result<Option<Moment>> {
        Ok(self.journal()?.last().map(|line| line.at))
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
