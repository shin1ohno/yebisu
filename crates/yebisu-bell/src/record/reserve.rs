//! Room on the disk that is kept for the record. Agents that build things fill
//! disks, and without room for its line no question reaches a device. So a file
//! of this program's own is given back to the system when nothing else is left,
//! which is room for some thousand lines: enough to go on, and to tell the owner.

use crate::paths::StateDir;
use rustix::fs::statvfs;

/// The reserve lies beside the files of the record, whose names all have an end.
const FILE: &str = "reserve";
const SIZE: usize = 1024 * 1024;
/// It is made only where there is much more room than that: it should not itself
/// be what fills the disk.
const ENOUGH: u64 = 4 * SIZE as u64;
/// Below this the lines of other hosts are no longer taken. They stay there and
/// come later, and the room is for this host's own questions.
const FOR_OWN: u64 = 16 * 1024 * 1024;
/// Between two tries to make it again.
const AGAIN_MS: u64 = 60_000;

pub(super) struct Reserve {
    folder: StateDir,
    there: bool,
    tried_ms: Option<u64>,
}

impl Reserve {
    pub(super) fn new(folder: StateDir) -> Self {
        let there = std::fs::metadata(folder.path().join(FILE))
            .is_ok_and(|file| file.is_file() && file.len() == SIZE as u64);
        Self {
            folder,
            there,
            tried_ms: None,
        }
    }

    pub(super) fn is_there(&self) -> bool {
        self.there
    }

    /// Makes it when it is missing and there is room. Failing is no error: then
    /// the disk is nearly full, which [`Reserve::is_there`] tells.
    pub(super) fn keep(&mut self, now_ms: u64) {
        let recently = |tried: u64| now_ms.saturating_sub(tried) < AGAIN_MS;
        if self.there || self.tried_ms.is_some_and(recently) {
            return;
        }
        self.tried_ms = Some(now_ms);
        if self.free().is_some_and(|free| free >= ENOUGH) {
            self.there = self.folder.write_private(FILE, &noise()).is_ok();
        }
    }

    /// Gives the room back. Returns whether there is more of it now.
    pub(super) fn release(&mut self) -> bool {
        std::mem::take(&mut self.there) && self.folder.remove(FILE).is_ok()
    }

    /// Whether lines that can wait may be written.
    pub(super) fn has_room_for_others(&self) -> bool {
        // A system that does not tell must not stop the record.
        self.there && self.free().is_none_or(|free| free >= FOR_OWN)
    }

    fn free(&self) -> Option<u64> {
        let disk = statvfs(self.folder.path()).ok()?;
        Some(disk.f_bavail.saturating_mul(disk.f_frsize))
    }
}

/// Bytes that no file system can make smaller.
fn noise() -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut bytes = Vec::with_capacity(SIZE);
    while bytes.len() < SIZE {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes
}

/// Whether an error means that the disk, or this user's share of it, is full.
pub(super) fn is_full(error: &crate::Error) -> bool {
    let crate::Error::File { source, .. } = error else {
        return false;
    };
    matches!(
        source.kind(),
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "reserve_tests.rs"]
mod tests;
