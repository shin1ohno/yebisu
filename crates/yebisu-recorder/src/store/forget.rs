//! Forgetting: the owner wants nothing to be left of a terminal.
//!
//! Its keys go first, and from then on nothing can be read but its text in index
//! files. Then the journal and the list of files say so, before anything slow
//! begins: whatever is interrupted after that, by a crash or a full disk, is
//! finished by the running recorder or by the next start. While the journal has
//! no room for it, an empty folder without a key says it.

use super::{Store, Trouble, aside, disk, lock, meta};
use crate::{Error, Result};
use yebisu_recall::model::TerminalUid;

const WHAT: &str = "a forgotten recording";

impl Store {
    /// Destroys everything there is of a terminal. It is not recorded again.
    /// Doing it twice does no more; false says so. After an error the rest goes
    /// as soon as the disk allows it.
    pub fn forget(&self, uid: TerminalUid) -> Result<bool> {
        let known = self.begin_forgetting(uid)?;
        let had = self.finish(uid)?;
        Ok(had || !known)
    }

    /// From here on nothing is written about it. Returns whether that was so
    /// before.
    fn begin_forgetting(&self, uid: TerminalUid) -> Result<bool> {
        // First, so that a tape that appears from here on is not written on.
        let known = !lock(&self.forgotten).insert(uid);
        let open = lock(&self.tapes).get(&uid).cloned();
        if !known && open.is_none() && !self.has_files(uid)? && !self.has_text(uid)? {
            lock(&self.forgotten).remove(&uid);
            return Err(Error::NoSuchTerminal);
        }
        if let Some(tape) = open {
            lock(&tape).forget(&self.cx);
        }
        lock(&self.unfinished).insert(uid);
        Ok(known)
    }

    /// Remembers that nothing of this identity is wanted, whether or not there is
    /// anything of it.
    pub fn bar(&self, uid: TerminalUid) -> Result<()> {
        if lock(&self.forgotten).insert(uid) {
            self.destroy(uid)?;
        }
        Ok(())
    }

    /// [`Self::forget`] without the text in index files, which can take minutes.
    /// [`Self::finish_forgetting`] goes on with that.
    pub fn forget_soon(&self, uid: TerminalUid) -> Result<bool> {
        self.begin_forgetting(uid)?;
        let had = self.destroy(uid)?;
        if had || self.has_text(uid)? {
            return Ok(true);
        }
        lock(&self.unfinished).remove(&uid);
        Ok(false)
    }

    /// Whether something of a forgotten terminal is still there.
    pub fn is_unfinished(&self, uid: TerminalUid) -> bool {
        lock(&self.unfinished).contains(&uid)
    }

    /// Whether the terminal has a folder, or had one that was put aside.
    fn has_files(&self, uid: TerminalUid) -> Result<bool> {
        Ok(self.cx.root.terminal(uid).exists() || !aside::of(&self.cx.root, uid)?.is_empty())
    }

    /// Does what is left of forgetting a terminal. Returns whether there was
    /// anything of it.
    fn finish(&self, uid: TerminalUid) -> Result<bool> {
        let had = self.destroy(uid)?;
        let text = self.forget_text(uid)?;
        lock(&self.unfinished).remove(&uid);
        Ok(had || text)
    }

    /// Its keys, the word of it, and its files.
    pub(super) fn destroy(&self, uid: TerminalUid) -> Result<bool> {
        let folder = self.cx.root.terminal(uid);
        let asides = aside::of(&self.cx.root, uid)?;
        let had = folder.exists() || !asides.is_empty();
        let mut trouble = Trouble::default();
        for folder in asides.iter().map(|aside| &aside.path).chain([&folder]) {
            if folder.exists() {
                trouble.note(meta::destroy_key(folder).map_err(Error::io(WHAT)));
            }
        }
        // What can still be read is not forgotten.
        trouble.over(())?;
        let mut trouble = Trouble::default();
        trouble.note(self.cx.claims_nothing(uid).map_err(Error::io(WHAT)));
        let noted = self.cx.note_forgotten(uid);
        trouble.note(self.cx.catalog().forget(uid));
        for aside in asides {
            trouble.note(aside.remove());
        }
        if !noted {
            let marked = disk::empty_folder(&folder);
            // There may be room now.
            if !self.cx.note_forgotten(uid) {
                return Err(Error::refused(match marked {
                    Ok(()) => {
                        "nothing of it can be read any more; the last traces go once the disk has \
                         room again"
                    }
                    Err(_) => {
                        "its key and files are gone, but the disk has no room to remember that it \
                         is forgotten: a recorder that starts anew would record it again. Make \
                         room, and forget it once more"
                    }
                }));
            }
        }
        trouble.note(disk::remove_folder(&folder).map_err(Error::io(WHAT)));
        // What had no room before may have some now.
        trouble.note(self.cx.catalog().forget(uid));
        trouble.over(had)
    }

    /// Finds terminals that were forgotten and of which something is left.
    pub(super) fn find_unfinished(&self) -> Result<()> {
        let forgotten = lock(&self.forgotten).clone();
        let mut left = Vec::new();
        {
            let catalog = self.cx.catalog();
            let said = |uid: &&TerminalUid| catalog.listing().is_forgotten(**uid);
            left.extend(forgotten.iter().filter(|uid| !said(uid)));
        }
        let texts = self.texts().list()?;
        let covers = texts.iter().flat_map(|info| &info.covers);
        left.extend(covers.map(|cover| cover.uid));
        left.extend(self.folders()?);
        left.extend(aside::all(&self.cx.root)?.iter().map(|aside| aside.uid));
        left.retain(|uid| forgotten.contains(uid));
        lock(&self.unfinished).extend(left);
        self.cx.catalog().clear_traces()
    }

    /// Goes on with what an error or a crash interrupted. To be called now and
    /// then; it costs nothing when there is nothing to do.
    pub fn finish_forgetting(&self) -> Result<()> {
        let left: Vec<TerminalUid> = lock(&self.unfinished).iter().copied().collect();
        let mut trouble = Trouble::default();
        for uid in left {
            trouble.note(self.finish(uid));
        }
        trouble.over(())
    }
}

impl super::Shared {
    /// Writes into the journal that a terminal was forgotten, if that is not
    /// there. False while the disk refuses it.
    fn note_forgotten(&self, uid: TerminalUid) -> bool {
        lock(&self.journal).forget(self.now(), uid)
    }
}

#[cfg(test)]
#[path = "forget_tests.rs"]
mod tests;
