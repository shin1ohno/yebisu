//! Deterministic transport stops for tests; never used in the application.
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

pub(crate) struct Latch {
    pub armed: AtomicBool,
    pub reached: AtomicBool,
    release: mpsc::Sender<()>,
    resume: Mutex<mpsc::Receiver<()>>,
}
impl Default for Latch {
    fn default() -> Self {
        let (release, resume) = mpsc::channel();
        Self {
            armed: AtomicBool::new(false),
            reached: AtomicBool::new(false),
            release,
            resume: Mutex::new(resume),
        }
    }
}
impl Latch {
    pub fn arm(&self) {
        self.reached.store(false, Ordering::Release);
        self.armed.store(true, Ordering::Release);
    }
    pub fn resume(&self) {
        let _ = self.release.send(());
    }
    pub fn pass(&self) {
        if self.armed.swap(false, Ordering::AcqRel) {
            self.reached.store(true, Ordering::Release);
            self.resume
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|e| panic!("latch: {e}"));
        }
    }
}
#[derive(Clone)]
pub(crate) struct Control {
    /// The longest a read waits: the 10 ms the stream once had by default; a
    /// test makes it a minute to show that nothing relies on it.
    pub idle: Duration,
    pub read: Arc<Latch>,
    pub after_read: Arc<Latch>,
    pub writing: Arc<Latch>,
    pub write_chunk: Arc<AtomicUsize>,
    /// 1: partial byte, 2: whole final write.
    pub write_mode: Arc<AtomicUsize>,
}
impl Default for Control {
    fn default() -> Self {
        Self {
            idle: Duration::from_millis(10),
            read: Arc::default(),
            after_read: Arc::default(),
            writing: Arc::default(),
            write_chunk: Arc::default(),
            write_mode: Arc::default(),
        }
    }
}

/// A client over `socket` whose stream `control` gates. Its reads return
/// every `Control::idle` though nothing comes, so a latch armed on a quiet
/// connection is reached.
pub(crate) fn connect(socket: UnixStream, control: Control) -> crate::Result<crate::core::Backend> {
    use crate::core::history::{CORE_ATTACH_HISTORY_LINES, CORE_SCROLLBACK_LINES};
    crate::core::Backend::layered(
        socket,
        control.idle,
        (CORE_SCROLLBACK_LINES, CORE_ATTACH_HISTORY_LINES),
        |socket| Guarded { socket, control },
    )
}
pub(crate) struct Guarded<S> {
    socket: S,
    control: Control,
}
impl<S: Read> Read for Guarded<S> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.control.read.pass();
        let read = self.socket.read(bytes);
        if matches!(read, Ok(n) if n > 0) {
            self.control.after_read.pass();
        }
        read
    }
}
impl<S: Write> Write for Guarded<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.control.write_mode.swap(0, Ordering::AcqRel) {
            1 => {
                let n = self.socket.write(&bytes[..1])?;
                self.control.writing.pass();
                Ok(n)
            }
            2 => {
                self.socket.write_all(bytes)?;
                self.control.writing.pass();
                Ok(bytes.len())
            }
            _ => {
                let chunk = self.control.write_chunk.load(Ordering::Acquire);
                self.socket.write(if chunk == 0 {
                    bytes
                } else {
                    &bytes[..bytes.len().min(chunk)]
                })
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}
