//! What a terminal's folder says about it beside its segments. It is sealed with
//! the terminal's own key, for it names directories and programs.

use super::disk::{self, Disk};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::Path,
};
use yebisu_recall::{
    Error as Damage,
    event_code::Cursor,
    model::{Event, Foreground, MAX_ITEMS, MAX_TEXT, Moment, Record, Status, TerminalUid},
    sealed::{Key, Opened, seal},
    segment::MAX_BODY,
};

/// A record has thousands of arguments at the very most.
const MAX_META: u64 = (MAX_ITEMS + MAX_TEXT) as u64 * 256;
/// A wrapped key is far smaller.
const MAX_KEY: u64 = 4 << 10;

/// The state between segments; what is in `live` comes on top.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    /// As it was last known.
    pub record: Record,
    /// When recording started.
    pub first: Moment,
    /// After the last closed segment.
    pub at: Moment,
    pub seq: u64,
    /// The number the next segment gets.
    pub next: u32,
    /// The digest of the last closed segment.
    pub digest: Option<[u8; 32]>,
    /// Segments below this were removed when their time was over.
    pub kept_from: u32,
    pub ended: bool,
    /// Since when the owner wants nothing recorded.
    pub paused: Option<Moment>,
    /// The recording says that nobody has seen the terminal since.
    pub lost: bool,
    /// Since when only its screen was read from time to time, where no gap says so
    /// yet.
    pub aside: Option<Moment>,
    pub stands: Stands,
}

/// What holds of a terminal beside its screen. Every segment says it again at
/// its start, so that nobody has to read the ones before it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stands {
    status: Option<Box<Status>>,
    title: Option<String>,
    foreground: Option<Box<Foreground>>,
}

impl Stands {
    pub(super) fn note(&mut self, event: &Event) {
        match event {
            Event::Status(status) => self.status.clone_from(status),
            Event::Title(title) => self.title = Some(title.clone()),
            Event::Foreground(program) => self.foreground.clone_from(program),
            _ => {}
        }
    }

    pub(super) fn events(&self) -> impl Iterator<Item = Event> {
        let status = self
            .status
            .clone()
            .map(|status| Event::Status(Some(status)));
        let program = self.foreground.clone();
        let program = program.map(|program| Event::Foreground(Some(program)));
        let title = self.title.clone().map(Event::Title);
        [status, title, program].into_iter().flatten()
    }
}

impl Meta {
    pub(super) fn cursor(&self) -> Cursor {
        Cursor {
            at: self.at,
            seq: self.seq,
        }
    }

    pub(super) fn load(folder: &Path, key: &Key, uid: TerminalUid) -> Result<Self> {
        const WHAT: &str = "a terminal's record";
        let file = disk::read(&folder.join("meta"), MAX_META)
            .map_err(Error::io(WHAT))?
            .ok_or_else(|| Error::io(WHAT)(io::ErrorKind::NotFound.into()))?;
        let plain = Opened::open(key, &label(uid), file)?.read_all()?;
        serde_json::from_slice(&plain).map_err(|_| Damage::Invalid(WHAT).into())
    }

    pub(super) fn save(
        &self,
        disk: &dyn Disk,
        folder: &Path,
        key: &Key,
        uid: TerminalUid,
    ) -> Result<()> {
        const WHAT: &str = "a terminal's record";
        let plain = serde_json::to_vec(self).map_err(|_| Damage::Invalid(WHAT))?;
        let sealed = seal(key, &label(uid), &plain)?;
        disk::replace(disk, &folder.join("meta"), &sealed).map_err(Error::io(WHAT))
    }
}

fn label(uid: TerminalUid) -> String {
    format!("meta {uid}")
}

fn key_label(uid: TerminalUid) -> String {
    format!("key {uid}")
}

/// The terminal's key; `None` when it was destroyed.
pub(super) fn load_key(folder: &Path, root: &Key, uid: TerminalUid) -> Result<Option<Key>> {
    let wrapped =
        disk::read(&folder.join("key"), MAX_KEY).map_err(Error::io("a terminal's key"))?;
    let key = wrapped
        // A crash of the host can leave the file its length and not its content.
        .filter(|wrapped| wrapped.iter().any(|byte| *byte != 0))
        .map(|wrapped| root.unwrap_key(&wrapped, &key_label(uid)));
    Ok(key.transpose()?)
}

/// Whether the folder has a key at all, whatever it is worth.
pub(super) fn has_key(folder: &Path) -> bool {
    match disk::read(&folder.join("key"), MAX_KEY) {
        Ok(Some(wrapped)) => wrapped.iter().any(|byte| *byte != 0),
        Ok(None) => false,
        Err(_) => true,
    }
}

pub(super) fn save_key(
    disk: &dyn Disk,
    folder: &Path,
    root: &Key,
    uid: TerminalUid,
    key: &Key,
) -> Result<()> {
    let wrapped = root.wrap(key, &key_label(uid))?;
    disk::replace(disk, &folder.join("key"), &wrapped).map_err(Error::io("a terminal's key"))
}

/// Destroys the key. It loses its name first, so that whatever comes next, the
/// folder has no key and says that its terminal was forgotten. Then it is
/// overwritten, since a removed file's blocks stay on the disk until something
/// else needs them.
pub(super) fn destroy_key(folder: &Path) -> io::Result<()> {
    let going = folder.join("key.gone");
    disk::step();
    match fs::rename(folder.join("key"), &going) {
        Ok(()) => disk::sync_folder_of(&going)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    match OpenOptions::new().write(true).open(&going) {
        Ok(file) => {
            let zeros = vec![0; usize::try_from(file.metadata()?.len()).unwrap_or(0)];
            disk::step();
            // On some file systems this writes elsewhere; the removal counts.
            let _ = (&file).write_all(&zeros).and_then(|()| file.sync_all());
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        // Without the right to write it can still be removed.
        Err(_) => {}
    }
    disk::remove(&going)?;
    disk::sync_folder_of(&going)
}

pub(super) fn segment_label(uid: TerminalUid, index: u32) -> String {
    format!("segment {uid} {index}")
}

pub(super) fn segment_name(index: u32) -> String {
    format!("{index}.seg")
}

/// The numbers of the segments in a terminal's folder, in order.
pub(super) fn segments(folder: &Path) -> io::Result<Vec<u32>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name();
        let index = name
            .to_str()
            .and_then(|name| name.strip_suffix(".seg"))
            .and_then(|index| index.parse::<u32>().ok());
        found.extend(index);
    }
    found.sort_unstable();
    Ok(found)
}

/// The segment as it was built, at any length a segment can have.
pub(super) fn read_segment(
    folder: &Path,
    key: &Key,
    uid: TerminalUid,
    index: u32,
) -> Result<Vec<u8>> {
    let file = open_segment(folder, key, uid, index)?;
    if file.len() > MAX_BODY as u64 {
        return Err(Damage::TooLarge {
            what: "segment",
            got: file.len(),
            limit: MAX_BODY as u64,
        }
        .into());
    }
    Ok(file.read_all()?)
}

/// The segment, to read any part of it.
pub(super) fn open_segment(
    folder: &Path,
    key: &Key,
    uid: TerminalUid,
    index: u32,
) -> Result<Opened<File>> {
    let file = File::open(folder.join(segment_name(index))).map_err(Error::io("a segment"))?;
    Ok(Opened::open(key, &segment_label(uid, index), file)?)
}
