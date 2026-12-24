//! Counts the bytes a Herdr 2 link has received. A link is alive while they
//! arrive, though the answer to a question waits behind a large frame
//! already on its way (issue 2057).
use crate::core::history;
use sheprd_core_client::{Core, CoreBackend};
use std::{
    io::{self, Read, Write},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

/// The bytes a link has received so far.
#[derive(Clone, Default)]
pub(crate) struct Arrived(Arc<AtomicU64>);

impl Arrived {
    pub(crate) fn bytes(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// The byte stream of a link, counting what it reads. The core client owns
/// it until the link ends.
struct Counted<S> {
    stream: S,
    arrived: Arrived,
}

impl<S: Read> Read for Counted<S> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = self.stream.read(bytes)?;
        self.arrived.0.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }
}

impl<S: Write> Write for Counted<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// The count of each live link, by the address of its `Core`, which every
/// clone of its backend shares. The pinned client has no place for it. An
/// entry whose stream is gone is dropped before its address is used again.
static LINKS: Mutex<Vec<(usize, Weak<AtomicU64>)>> = Mutex::new(Vec::new());

fn address(backend: &CoreBackend) -> usize {
    std::ptr::from_ref(backend.core()).addr()
}

/// The Herdr 2 client over `stream`, with the history policy, counted.
pub(crate) fn over(stream: impl Read + Write + Send + 'static) -> crate::Result<CoreBackend> {
    let arrived = Arrived::default();
    let counted = Counted {
        stream,
        arrived: arrived.clone(),
    };
    let backend = history::backend(Core::over(counted)?);
    let address = address(&backend);
    let mut links = LINKS.lock().unwrap_or_else(PoisonError::into_inner);
    links.retain(|(link, count)| *link != address && count.strong_count() > 0);
    links.push((address, Arc::downgrade(&arrived.0)));
    Ok(backend)
}

/// The count of `backend`'s link, while it has a stream.
pub(crate) fn of(backend: &CoreBackend) -> Option<Arrived> {
    let address = address(backend);
    let links = LINKS.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, count) = links.iter().find(|(link, _)| *link == address)?;
    count.upgrade().map(Arrived)
}
