//! Where the bytes of an index file come from.

use super::BAD;
use crate::Result;
use std::sync::Arc;

/// Bytes that can be read at any place, from several threads at once.
pub trait Source: Send + Sync {
    fn len(&self) -> u64;

    /// Fills `out` from `offset`. Bytes past the end are an error.
    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<()>;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Source for [u8] {
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<()> {
        let from = usize::try_from(offset).map_err(|_| BAD)?;
        let to = from.checked_add(out.len()).ok_or(BAD)?;
        out.copy_from_slice(self.get(from..to).ok_or(BAD)?);
        Ok(())
    }
}

impl Source for Vec<u8> {
    fn len(&self) -> u64 {
        self.as_slice().len() as u64
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<()> {
        self.as_slice().read_at(offset, out)
    }
}

macro_rules! through {
    ($($pointer:ty),*) => {$(
        impl<T: Source + ?Sized> Source for $pointer {
            fn len(&self) -> u64 {
                (**self).len()
            }

            fn read_at(&self, offset: u64, out: &mut [u8]) -> Result<()> {
                (**self).read_at(offset, out)
            }
        }
    )*};
}
through!(&T, Box<T>, Arc<T>);

#[cfg(feature = "seal")]
pub use sealed::{Cache, Sealed};

#[cfg(feature = "seal")]
mod sealed {
    use super::{BAD, Result, Source};
    use crate::sealed::{Opened, ReadAt};
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
    };
    use zeroize::Zeroizing;

    /// Bytes of a sealed block: what is unsealed at once.
    const BLOCK: u64 = 64 << 10;

    type Block = Arc<Zeroizing<Vec<u8>>>;

    /// Unsealed blocks of any number of files, up to a number of bytes. The next
    /// keystroke asks for most of what the last one asked for.
    pub struct Cache {
        most: usize,
        next: AtomicU64,
        held: Mutex<Held>,
    }

    #[derive(Default)]
    struct Held {
        blocks: HashMap<(u64, u64), (Block, u64)>,
        bytes: usize,
        /// Counts what was asked for, so that the oldest shows.
        clock: u64,
    }

    impl Cache {
        pub fn new(most_bytes: usize) -> Arc<Self> {
            Arc::new(Self {
                most: most_bytes,
                next: AtomicU64::new(0),
                held: Mutex::default(),
            })
        }

        /// Bytes held now.
        pub fn bytes(&self) -> usize {
            self.held().bytes
        }

        /// Forgets every block.
        pub fn clear(&self) {
            *self.held() = Held::default();
        }

        fn held(&self) -> MutexGuard<'_, Held> {
            // Nothing in here can be left half done.
            self.held.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn get(&self, key: (u64, u64)) -> Option<Block> {
            let mut held = self.held();
            held.clock += 1;
            let clock = held.clock;
            held.blocks.get_mut(&key).map(|(block, used)| {
                *used = clock;
                Arc::clone(block)
            })
        }

        fn put(&self, key: (u64, u64), block: Block) {
            if block.len() > self.most {
                return;
            }
            let mut held = self.held();
            let clock = held.clock;
            held.bytes += block.len();
            if let Some((before, _)) = held.blocks.insert(key, (block, clock)) {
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
    }

    /// An index file inside a sealed file, from `start` to its end.
    pub struct Sealed<R: ReadAt> {
        file: Opened<R>,
        start: u64,
        cache: Arc<Cache>,
        /// The file's name in the cache.
        number: u64,
    }

    impl<R: ReadAt> Sealed<R> {
        pub fn new(file: Opened<R>, start: u64, cache: Arc<Cache>) -> Result<Self> {
            if start > file.len() {
                return Err(BAD);
            }
            let number = cache.next.fetch_add(1, Ordering::Relaxed);
            Ok(Self {
                file,
                start,
                cache,
                number,
            })
        }

        /// The block and how many bytes it has.
        fn block(&self, number: u64) -> Result<Block> {
            let key = (self.number, number);
            if let Some(block) = self.cache.get(key) {
                return Ok(block);
            }
            let from = number * BLOCK;
            let len = self.file.len().saturating_sub(from).min(BLOCK);
            let block = self.file.read_at(from, len as usize)?;
            let block = Arc::new(Zeroizing::new(block));
            self.cache.put(key, Arc::clone(&block));
            Ok(block)
        }
    }

    impl<R: ReadAt + Send + Sync> Source for Sealed<R> {
        fn len(&self) -> u64 {
            self.file.len() - self.start
        }

        fn read_at(&self, offset: u64, mut out: &mut [u8]) -> Result<()> {
            let mut at = offset.checked_add(self.start).ok_or(BAD)?;
            let end = at.checked_add(out.len() as u64).ok_or(BAD)?;
            if end > self.file.len() {
                return Err(BAD);
            }
            while !out.is_empty() {
                let block = self.block(at / BLOCK)?;
                let rest = block.get((at % BLOCK) as usize..).unwrap_or_default();
                let count = rest.len().min(out.len());
                if count == 0 {
                    return Err(BAD);
                }
                let (now, later) = out.split_at_mut(count);
                now.copy_from_slice(&rest[..count]);
                out = later;
                at += count as u64;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
