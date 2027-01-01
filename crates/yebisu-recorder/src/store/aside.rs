//! What does not read is put aside, for whoever wants to look at it, in a folder
//! beside the terminal's own: `<uid>.<moment>.damaged`. It can hold what the
//! terminal showed, so it goes like any recording: when its time is over, when
//! there is no room, and first of all when its terminal is forgotten.

use super::{Shared, disk, live, meta};
use crate::{Error, Result};
use std::{fs, io, path::PathBuf};
use yebisu_recall::model::{Moment, TerminalUid};

const WHAT: &str = "a damaged recording";
const ENDING: &str = ".damaged";

/// A folder that was put aside.
#[derive(Debug, Clone)]
pub(super) struct Aside {
    pub uid: TerminalUid,
    pub at: Moment,
    pub path: PathBuf,
}

impl Aside {
    /// Bytes on the disk.
    pub fn size(&self) -> u64 {
        let files = fs::read_dir(&self.path).into_iter().flatten().flatten();
        files
            .filter_map(|file| file.metadata().ok())
            .map(|found| found.len())
            .sum()
    }

    /// Destroys it, its key first.
    pub fn remove(&self) -> Result<()> {
        meta::destroy_key(&self.path)
            .and_then(|()| disk::remove_folder(&self.path))
            .map_err(Error::io(WHAT))
    }
}

/// Everything that was put aside, the oldest first.
pub(super) fn all(root: &super::Root) -> Result<Vec<Aside>> {
    let entries = match fs::read_dir(root.terminals()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::io(WHAT)(error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(Error::io(WHAT))?;
        let name = entry.file_name();
        let parts = name
            .to_str()
            .and_then(|name| name.strip_suffix(ENDING)?.split_once('.'));
        if let Some((uid, at)) = parts
            && let (Ok(uid), Ok(at)) = (uid.parse(), at.parse())
        {
            found.push(Aside {
                uid,
                at: Moment(at),
                path: entry.path(),
            });
        }
    }
    found.sort_by_key(|aside| aside.at);
    Ok(found)
}

/// Those of one terminal.
pub(super) fn of(root: &super::Root, uid: TerminalUid) -> Result<Vec<Aside>> {
    let mut found = all(root)?;
    found.retain(|aside| aside.uid == uid);
    Ok(found)
}

/// A name that nothing has.
fn free(cx: &Shared, uid: TerminalUid) -> PathBuf {
    let mut at = cx.now().0;
    loop {
        let path = cx.root.terminals().join(format!("{uid}.{at}{ENDING}"));
        if !path.exists() {
            return path;
        }
        at += 1;
    }
}

/// Puts a terminal's whole folder aside, or the terminal would never be recorded
/// again.
pub(super) fn put_folder(cx: &Shared, uid: TerminalUid) -> Result<()> {
    cx.damaged(uid, None);
    fs::rename(cx.root.terminal(uid), free(cx, uid)).map_err(Error::io(WHAT))
}

/// Puts a copy of an unfinished segment aside. The file itself stays until what
/// can be read of it is safe in another.
pub(super) fn copy_live(cx: &Shared, uid: TerminalUid, index: u32) {
    cx.damaged(uid, Some(index));
    let live = live::path(&cx.root.terminal(uid));
    let aside = free(cx, uid);
    let copy = aside.join(format!("live.{index}"));
    // Nobody but a curious person misses it if this fails.
    let _ = disk::new_folder(&aside)
        .and_then(|()| fs::hard_link(&live, &copy).or_else(|_| fs::copy(&live, &copy).map(drop)))
        .inspect_err(|_| {
            let _ = disk::remove_folder(&aside);
        });
}
