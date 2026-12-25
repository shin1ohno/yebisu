//! The host record on disk: one JSON line per event, synced before the effect
//! it describes (docs/bell-contract.md, "Receipts and the host record").
//!
//! One thread owns the file. [`RecordHandle::append`] returns only after the
//! line is on disk; when it fails, the line is not in the record, and whoever
//! asked must not go on as if it were.
//!
//! - [`reader`]: every line back, damage included;
//! - [`recover`]: what an earlier run left open;
//! - `copies`: the lines that a satellite's hub writes down too;
//! - `writer`: the thread, the files and the repair of a torn end.

mod copies;
pub mod reader;
pub mod recover;
mod writer;

use crate::{Error, Result, clock::SharedClock, paths, paths::StateDir};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use tokio::sync::{mpsc, oneshot};
use yebisu_bell_core::{id::Epoch, record::Event};

pub use copies::Copies;
pub use reader::{Damage, Fault, Item, Reader, contents, read};
pub use recover::{Copied, Decided, Recovered};

/// The directory inside the state directory.
const FOLDER: &str = "record";
/// Appends waiting for the disk; more callers than this wait for a place.
const QUEUE: usize = 256;

/// Events for the writer, and where it says whether they are on disk.
#[derive(Debug)]
pub struct Append {
    pub events: Vec<Event>,
    pub done: oneshot::Sender<Result<()>>,
    /// Nothing may be written after these.
    pub last: bool,
}

/// The way to the writer. Clones share one record.
#[derive(Clone, Debug)]
pub struct RecordHandle {
    epoch: Epoch,
    queue: mpsc::Sender<Append>,
    failing: Arc<AtomicBool>,
    copies: Copies,
}

impl RecordHandle {
    /// A handle and the writer's end of its queue. [`open`] puts the real writer
    /// there; a test can play a slow or broken disk.
    pub fn new(epoch: Epoch) -> (Self, mpsc::Receiver<Append>) {
        let (queue, appends) = mpsc::channel(QUEUE);
        let handle = Self {
            epoch,
            queue,
            failing: Arc::default(),
            copies: Copies::default(),
        };
        (handle, appends)
    }

    /// The lines for this host's hub.
    pub(crate) fn copies(&self) -> &Copies {
        &self.copies
    }

    /// The run that every line of this handle belongs to.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// Whether the last append failed, for `yebisu-bell status`.
    pub fn failing(&self) -> bool {
        self.failing.load(Ordering::Relaxed)
    }

    /// Writes one line and returns when it is on disk.
    pub async fn append(&self, event: Event) -> Result<()> {
        self.append_all(vec![event]).await
    }

    /// Writes several lines with nothing between them, all or none.
    pub async fn append_all(&self, events: Vec<Event>) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        self.send(events, false).await
    }

    /// Writes the last line of this run and closes the record. Whatever still
    /// comes from other tasks is refused, so `stop` is really the end.
    pub async fn finish(&self) -> Result<()> {
        self.send(vec![Event::Stop {}], true).await
    }

    async fn send(&self, events: Vec<Event>, last: bool) -> Result<()> {
        let (done, written) = oneshot::channel();
        let result = match self.queue.send(Append { events, done, last }).await {
            Ok(()) => written.await.unwrap_or(Err(Error::Stopped("the record"))),
            Err(_) => Err(Error::Stopped("the record")),
        };
        self.failing.store(result.is_err(), Ordering::Relaxed);
        result
    }
}

/// Opens the record of `state` for writing, repairs its end, and returns what
/// earlier runs left open. Blocks on the disk; only one process can do this for
/// one state directory at a time.
pub fn open(
    state: &StateDir,
    clock: SharedClock,
    epoch: Epoch,
) -> Result<(RecordHandle, Recovered)> {
    let folder = state.directory(FOLDER)?;
    let (writer, recovered) = writer::Writer::open(folder, clock, epoch)?;
    let (handle, appends) = RecordHandle::new(epoch);
    let copies = handle.copies.clone();
    thread::Builder::new()
        .name("bell-record".to_owned())
        .spawn(move || writer.run(appends, &copies))
        .map_err(paths::failed("start the writer of", state.path()))?;
    Ok((handle, recovered))
}
