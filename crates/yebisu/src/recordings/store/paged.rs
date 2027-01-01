//! A stored file that is read in small parts, in any order, by several threads:
//! what `yebisu_recall`'s index asks of a file.
use super::Stored;
use crate::Error;
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};
use yebisu_recall::{Error as Damage, Result, index};

/// Bytes unsealed at once: one sealed block, of which a piece has four.
const BLOCK: u64 = 64 << 10;

type Block = Arc<Vec<u8>>;

/// Unsealed blocks of all files together, up to a number of bytes. The next
/// letter typed asks for most of what the last one asked for.
pub(crate) struct Blocks {
    most: usize,
    next: AtomicU64,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// By file and number, each with when it was used last.
    blocks: HashMap<(u64, u64), (Block, u64)>,
    bytes: usize,
    clock: u64,
}

impl Blocks {
    pub(crate) fn new(most: usize) -> Self {
        Self {
            most,
            next: AtomicU64::new(0),
            held: Mutex::default(),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets go of everything, what was forgotten above all.
    pub(crate) fn clear(&self) {
        *self.held() = Held::default();
    }

    fn get(&self, key: (u64, u64)) -> Option<Block> {
        let mut held = self.held();
        held.clock += 1;
        let clock = held.clock;
        let (block, used) = held.blocks.get_mut(&key)?;
        *used = clock;
        Some(Arc::clone(block))
    }

    fn put(&self, key: (u64, u64), block: &Block) {
        let mut held = self.held();
        let clock = held.clock;
        held.bytes += block.len();
        if let Some((before, _)) = held.blocks.insert(key, (Arc::clone(block), clock)) {
            held.bytes -= before.len();
        }
        while held.bytes > self.most {
            let oldest = held.blocks.iter().min_by_key(|(_, (_, used))| *used);
            let Some(key) = oldest.map(|(key, _)| *key) else {
                break;
            };
            if let Some((block, _)) = held.blocks.remove(&key) {
                held.bytes -= block.len();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.held().bytes
    }
}

/// Keeps no file open: a year of text has more pieces than a process may have
/// files.
pub(crate) struct Paged {
    file: Stored,
    /// The file's name among the blocks.
    number: u64,
    blocks: Arc<Blocks>,
}

impl Paged {
    pub(super) fn new(file: Stored, blocks: Arc<Blocks>) -> Self {
        let number = blocks.next.fetch_add(1, Ordering::Relaxed);
        Self {
            file,
            number,
            blocks,
        }
    }

    fn block(&self, number: u64) -> Result<Block> {
        let key = (self.number, number);
        if let Some(block) = self.blocks.get(key) {
            return Ok(block);
        }
        let from = number * BLOCK;
        let len = self.file.len().saturating_sub(from).min(BLOCK);
        let len = usize::try_from(len).map_err(|_| Damage::Invalid("size of a block"))?;
        let block = self.file.read_at(from, len);
        self.file.rest();
        // Never the kind of error that says something about the content.
        let block = Arc::new(block.map_err(|error| match error {
            Error::Storage(error) => Damage::Io(error),
            other => Damage::Io(io::Error::other(other.to_string())),
        })?);
        self.blocks.put(key, &block);
        Ok(block)
    }
}

impl index::Source for Paged {
    fn len(&self) -> u64 {
        self.file.len()
    }

    fn read_at(&self, offset: u64, mut out: &mut [u8]) -> Result<()> {
        const END: Damage = Damage::Truncated("stored file");
        let end = offset.checked_add(out.len() as u64).ok_or(END)?;
        if end > self.file.len() {
            return Err(END);
        }
        let mut at = offset;
        while !out.is_empty() {
            let block = self.block(at / BLOCK)?;
            let inside = usize::try_from(at % BLOCK).map_err(|_| END)?;
            let rest = block.get(inside..).unwrap_or_default();
            let count = rest.len().min(out.len());
            if count == 0 {
                return Err(END);
            }
            let (now, later) = out.split_at_mut(count);
            now.copy_from_slice(&rest[..count]);
            out = later;
            at += count as u64;
        }
        Ok(())
    }
}
