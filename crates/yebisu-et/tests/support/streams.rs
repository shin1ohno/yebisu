//! What the tests of a running stream share: opening one to a served fake,
//! waiting for a condition, a stand-in for Core's worker thread, and a small
//! random number generator, so that a failing run can be repeated.

#![allow(dead_code)]

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use yebisu_et::proto::InitialPayload;
use yebisu_et::secret::{ClientId, Passkey};
use yebisu_et::session::{OUTPUT_LIMIT, Session, Status, Timing};
use yebisu_et::stream::{self, Dial, EtHandle, EtStream};

use crate::fake_server::{CLIENT_ID, PASSKEY, Served};

pub type Failure = Box<dyn std::error::Error>;
pub type TestResult = Result<(), Failure>;

/// The longest a test waits for any one thing.
pub const LIMIT: Duration = Duration::from_secs(10);

/// Waits until `condition` holds, at most [`LIMIT`].
pub fn eventually(condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + LIMIT;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(1));
    }
    condition()
}

/// A stream that dials with `dial`, whatever comes of it.
pub fn spawn(dial: Dial, timing: Timing) -> Result<(EtStream, EtHandle), Failure> {
    let session = Session::new(
        ClientId::from_ascii(CLIENT_ID)?,
        Passkey::from_ascii(PASSKEY)?,
        InitialPayload::pipe("hc connect".to_owned(), 3600),
        timing,
    )?;
    Ok(stream::spawn(session, dial, timing)?)
}

/// A stream connected to `served`.
pub fn open(served: &Served, timing: Timing) -> Result<(EtStream, EtHandle), Failure> {
    let address = served.address;
    let (stream, handle) = spawn(Box::new(move || TcpStream::connect(address)), timing)?;
    if !eventually(|| handle.status() == Status::Connected) {
        return Err("the stream never connected".into());
    }
    Ok((stream, handle))
}

/// More output than the stream holds while nobody reads it. Returns its
/// length once the stream is full and its worker has nothing left to do.
pub fn overfill(served: &Served, handle: &EtHandle) -> Result<usize, Failure> {
    let chunk = vec![b'f'; 64 * 1024];
    let total = OUTPUT_LIMIT + 8 * chunk.len();
    for _ in 0..total / chunk.len() {
        served.lock()?.send_stdout(&chunk)?;
    }
    if !eventually(|| handle.output_len() >= OUTPUT_LIMIT) {
        return Err("the output never filled".into());
    }
    thread::sleep(Duration::from_millis(100));
    Ok(total)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Frames Core's worker writes before it reads again
/// (F:sheprd-core-client/src/connection.rs:47-48).
const WRITE_BATCH: usize = 64;

/// What a [`CoreThread`] read.
#[derive(Default)]
struct Taken {
    bytes: Vec<u8>,
    last: Option<Instant>,
    failed: Option<String>,
}

/// Core's worker (F:sheprd-core-client/src/connection.rs:401-453): one thread
/// that writes at most 64 queued frames, then reads the stream once. Nothing
/// but the read's return makes it look at its queue.
pub struct CoreThread {
    frames: Option<SyncSender<Vec<u8>>>,
    handle: EtHandle,
    taken: Arc<Mutex<Taken>>,
    /// Stops the thread between two reads, as a stalled reader.
    pub stalled: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl CoreThread {
    pub fn start(mut stream: EtStream, handle: EtHandle) -> Result<Self, Failure> {
        let (frames, queue) = mpsc::sync_channel::<Vec<u8>>(1024);
        let taken = Arc::new(Mutex::new(Taken::default()));
        let stalled = Arc::new(AtomicBool::new(false));
        let thread = {
            let (taken, stalled) = (Arc::clone(&taken), Arc::clone(&stalled));
            thread::Builder::new()
                .name("herdr-core".to_owned())
                .spawn(move || {
                    let mut buf = vec![0_u8; 64 * 1024];
                    loop {
                        for _ in 0..WRITE_BATCH {
                            match queue.try_recv() {
                                Ok(frame) => {
                                    if let Err(error) = stream.write_all(&frame) {
                                        locked(&taken).failed = Some(error.to_string());
                                        return;
                                    }
                                }
                                Err(TryRecvError::Empty) => break,
                                Err(TryRecvError::Disconnected) => return,
                            }
                        }
                        while stalled.load(Ordering::SeqCst) {
                            thread::sleep(Duration::from_millis(2));
                        }
                        match stream.read(&mut buf) {
                            Ok(0) => return,
                            Ok(count) => {
                                let mut taken = locked(&taken);
                                taken.last = Some(Instant::now());
                                taken
                                    .bytes
                                    .extend_from_slice(buf.get(..count).unwrap_or_default());
                            }
                            Err(error) if error.kind() == ErrorKind::TimedOut => {}
                            Err(error) => {
                                locked(&taken).failed = Some(error.to_string());
                                return;
                            }
                        }
                    }
                })?
        };
        Ok(Self {
            frames: Some(frames),
            handle,
            taken,
            stalled,
            thread: Some(thread),
        })
    }

    /// Queues a frame without telling anyone.
    pub fn queue(&self, frame: Vec<u8>) -> TestResult {
        self.frames
            .as_ref()
            .ok_or("the queue is closed")?
            .send(frame)?;
        Ok(())
    }

    /// Queues a frame, then nudges, as yebisu does.
    pub fn send(&self, frame: Vec<u8>) -> TestResult {
        self.queue(frame)?;
        self.handle.nudge();
        Ok(())
    }

    /// Everything read so far.
    pub fn output(&self) -> Vec<u8> {
        locked(&self.taken).bytes.clone()
    }

    pub fn output_len(&self) -> usize {
        locked(&self.taken).bytes.len()
    }

    /// When the last read with output returned.
    pub fn last_read(&self) -> Option<Instant> {
        locked(&self.taken).last
    }

    /// Why the thread gave up, if it did.
    pub fn failed(&self) -> Option<String> {
        locked(&self.taken).failed.clone()
    }
}

impl Drop for CoreThread {
    fn drop(&mut self) {
        self.stalled.store(false, Ordering::SeqCst);
        drop(self.frames.take());
        self.handle.nudge();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// xorshift64*: the same seed gives the same test.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// A number below `bound`.
    pub fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) % bound.max(1)
    }

    pub fn length(&mut self, bound: u64) -> usize {
        usize::try_from(self.below(bound)).unwrap_or_default()
    }

    pub fn millis(&mut self, bound: u64) -> Duration {
        Duration::from_millis(self.below(bound))
    }
}
