//! One file on its way from the host, piece by piece.
use super::disk::Disk as _;
use super::{
    Item, PIECE, Store, disk, lock, pieces,
    stored::{piece_label, piece_path},
};
use crate::Result;
use sha2::{Digest as _, Sha256};
use std::path::PathBuf;
use yebisu_recall::{
    Error as Damage,
    model::HostId,
    sealed::{Key, seal},
    sync::{FileName, MAX_GET},
};

/// What became of a file after some bytes of it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    More,
    /// It is here, and what the host announced. The content, if it was all in
    /// memory anyway.
    Whole(Option<Vec<u8>>),
    /// It is not what the host announced; nothing of it was kept.
    Wrong,
    /// The host no longer has it, or it was forgotten here.
    Gone,
}

pub(crate) struct Download<'a> {
    store: &'a Store,
    id: HostId,
    name: FileName,
    item: Item,
    key: Key,
    folder: PathBuf,
    hash: Sha256,
    /// Bytes in the pieces that are stored.
    done: u64,
    /// The same as the list has it. When that says otherwise, the pieces were
    /// given up for another file meanwhile.
    known: u64,
    /// The piece being filled.
    piece: Vec<u8>,
}

impl Store {
    /// Starts or goes on with a file. `None` when it is here, or not listed.
    pub(crate) fn fetch(&self, id: HostId, name: &FileName) -> Result<Option<Download<'_>>> {
        let item = self.with(id, |shelf| shelf.catalog.item(name).copied());
        let Some(item) = item.flatten().filter(|item| !item.held()) else {
            return Ok(None);
        };
        // Pieces that were given up have left the disk before new ones come.
        drop(lock(&self.leaving));
        let mut download = Download {
            store: self,
            id,
            name: name.clone(),
            item,
            key: self.file_key(id, name, true)?,
            folder: self.folder(id, name),
            hash: Sha256::new(),
            done: 0,
            known: item.stored,
            piece: Vec::new(),
        };
        // The last piece says that the whole was checked: it must not be there
        // while others are missing.
        let last = piece_path(&download.folder, name, pieces(item.len) - 1);
        disk::gone(self.disk.remove_file(&last))?;
        while download.done < item.stored {
            match download.stored_piece() {
                Ok(bytes) => {
                    download.hash.update(&bytes);
                    download.done += PIECE;
                }
                // Lost in a crash: from here on it comes again.
                Err(_) => break,
            }
        }
        Ok(Some(download))
    }
}

impl Download<'_> {
    /// The next bytes to ask for.
    pub(crate) fn wanted(&self) -> (u64, u32) {
        let at = self.done + self.piece.len() as u64;
        let end = (self.done + PIECE).min(self.item.len);
        let len = (end - at).min(u64::from(MAX_GET));
        (at, u32::try_from(len).unwrap_or(MAX_GET))
    }

    pub(crate) fn len(&self) -> u64 {
        self.item.len
    }

    /// Bytes that need not come again, but for a kill.
    pub(crate) fn done(&self) -> u64 {
        self.done + self.piece.len() as u64
    }

    pub(crate) fn is_of(&self, name: &FileName) -> bool {
        self.name == *name
    }

    /// Whether what it has stored is still there and still wanted.
    pub(crate) fn goes_on(&self) -> bool {
        let item = self
            .store
            .with(self.id, |shelf| shelf.catalog.item(&self.name).copied());
        item.flatten()
            .is_some_and(|item| item.sha256 == self.item.sha256 && item.stored == self.known)
    }

    fn stored_piece(&self) -> Result<Vec<u8>> {
        let number = self.done / PIECE;
        let sealed = super::read_small(&piece_path(&self.folder, &self.name, number))?;
        let label = piece_label(self.id, &self.name, number);
        let bytes = super::Opened::open(&self.key, &label, sealed)?.read_all()?;
        if bytes.len() as u64 != PIECE {
            return Err(Damage::Invalid("size of a piece").into());
        }
        Ok(bytes)
    }

    /// Takes the answer to [`Self::wanted`].
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<Progress> {
        let (_, wanted) = self.wanted();
        if bytes.is_empty() || bytes.len() > wanted as usize {
            return Err(Damage::Invalid("length of file data").into());
        }
        self.piece.extend_from_slice(bytes);
        let end = self.done() == self.item.len;
        if !end && (self.piece.len() as u64) < PIECE {
            return Ok(Progress::More);
        }
        self.hash.update(&self.piece);
        if end && self.hash.finalize_reset()[..] != self.item.sha256 {
            self.store.damaged(self.id, &self.name)?;
            return Ok(Progress::Wrong);
        }
        let number = self.done / PIECE;
        let label = piece_label(self.id, &self.name, number);
        let sealed = seal(&self.key, &label, &self.piece)?;
        if !self.goes_on() {
            return Ok(Progress::Gone);
        }
        let path = piece_path(&self.folder, &self.name, number);
        if end {
            disk::replace(&self.store.disk, &path, &sealed)?;
        } else {
            // One that a crash loses is missed when the file is read, or when
            // this goes on, and comes again. Waiting for the disk each time
            // would cost more than that.
            disk::place(&self.store.disk, &path, &sealed)?;
        }
        self.done += self.piece.len() as u64;
        if !self.note() {
            // Forgotten while it was being written.
            disk::gone(self.store.disk.remove_file(&path))?;
            return Ok(Progress::Gone);
        }
        let piece = std::mem::take(&mut self.piece);
        Ok(if end {
            Progress::Whole((number == 0).then_some(piece))
        } else {
            Progress::More
        })
    }

    /// Writes down how much is stored; false when the file is not listed, or
    /// when what was stored of it had to go.
    fn note(&mut self) -> bool {
        let mut inner = lock(&self.store.inner);
        let Some(shelf) = inner.hosts.get_mut(&self.id) else {
            return false;
        };
        let Some(item) = shelf.catalog.item_mut(&self.name) else {
            return false;
        };
        if item.sha256 != self.item.sha256 || item.stored != self.known {
            return false;
        }
        item.stored = self.done;
        shelf.stored = shelf.stored.saturating_sub(self.known) + self.done;
        self.known = self.done;
        shelf.revision += 1;
        true
    }
}
