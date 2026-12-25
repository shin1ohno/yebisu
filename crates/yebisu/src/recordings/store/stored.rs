//! A complete file on the disk, and what an error about one means.
use super::{Damage, PIECE, lock};
use crate::{Error, Result};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use yebisu_recall::{
    model::HostId,
    sealed::{Key, Opened},
    sync::FileName,
};

/// Why a complete file does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bad {
    /// The copy here is damaged, or gone: it comes again.
    Copy,
    /// It is what the host announced, so the same would come again.
    Unreadable,
    /// Its recorder is newer than this app, which an update of the app can read.
    Newer,
}

impl Bad {
    /// `None` when the disk or the key refused, which passes.
    pub(crate) fn of(error: &Error) -> Option<Self> {
        match error {
            Error::Recording(Damage::Io(error)) | Error::Storage(error) => {
                let is_copy = matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                );
                is_copy.then_some(Self::Copy)
            }
            Error::Recording(damage) => Some(Self::of_content(damage)),
            _ => None,
        }
    }

    /// The same for an error of whoever read the content, not the disk.
    pub(crate) fn of_content(damage: &Damage) -> Self {
        match damage {
            Damage::Version { .. } => Self::Newer,
            _ => Self::Unreadable,
        }
    }
}

/// Whether an error means that the file, not the disk, is bad.
#[cfg(test)]
pub(crate) fn is_damage(error: &Error) -> bool {
    Bad::of(error).is_some()
}

/// Tells damage of the copy here, which the seal shows, from what is wrong with
/// the content.
pub(super) fn copy(error: Error) -> Error {
    match error {
        Error::Recording(Damage::Io(error)) => Error::Storage(error),
        Error::Recording(damage) => io::Error::new(io::ErrorKind::InvalidData, damage).into(),
        other => other,
    }
}

pub(super) fn piece_label(id: HostId, name: &FileName, piece: u64) -> String {
    match name {
        FileName::Segment { uid, index } => format!("{id} {uid} {index}.{piece}"),
        FileName::Index { id: file } => format!("{id} text {file}.{piece}"),
    }
}

pub(super) fn piece_path(folder: &Path, name: &FileName, piece: u64) -> PathBuf {
    match name {
        FileName::Segment { index, .. } => folder.join(format!("{index}.{piece}")),
        FileName::Index { id } => folder.join(format!("{id}.{piece}")),
    }
}

/// A complete file on the disk. It stays readable while it is open, also when
/// it is removed meanwhile, as far as its pieces were opened.
pub(crate) struct Stored {
    pub(super) folder: PathBuf,
    pub(super) key: Key,
    pub(super) host: HostId,
    pub(super) name: FileName,
    pub(super) len: u64,
    /// The piece read last.
    pub(super) open: Mutex<Option<(u64, Arc<Opened<File>>)>>,
}

impl Stored {
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    fn piece(&self, piece: u64) -> Result<Arc<Opened<File>>> {
        if let Some((number, open)) = &*lock(&self.open)
            && *number == piece
        {
            return Ok(Arc::clone(open));
        }
        let file = File::open(piece_path(&self.folder, &self.name, piece))?;
        let label = piece_label(self.host, &self.name, piece);
        let open = Arc::new(Opened::open(&self.key, &label, file)?);
        let expected = (self.len - piece * PIECE).min(PIECE);
        if open.len() != expected {
            return Err(Damage::Invalid("size of a piece").into());
        }
        *lock(&self.open) = Some((piece, Arc::clone(&open)));
        Ok(open)
    }

    /// Closes the piece read last.
    pub(super) fn rest(&self) {
        *lock(&self.open) = None;
    }

    /// Exactly `len` bytes from `offset`.
    pub(crate) fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        self.read_part(offset, len).map_err(copy)
    }

    fn read_part(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let end = offset.checked_add(len as u64);
        let Some(end) = end.filter(|end| *end <= self.len) else {
            return Err(Damage::Truncated("stored file").into());
        };
        let mut out = Vec::with_capacity(len);
        let mut at = offset;
        while at < end {
            let piece = at / PIECE;
            let inside = at % PIECE;
            let some = (PIECE - inside).min(end - at);
            let some = usize::try_from(some).map_err(|_| Damage::Invalid("size of a piece"))?;
            out.extend(self.piece(piece)?.read_at(inside, some)?);
            at += some as u64;
        }
        Ok(out)
    }
}
