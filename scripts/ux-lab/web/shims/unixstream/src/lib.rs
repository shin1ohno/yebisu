//! An in-memory `UnixStream::pair()` for builds without sockets.
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::Shutdown,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const CAPACITY: usize = 256 * 1024;

#[derive(Default, Debug)]
struct Pipe {
    state: Mutex<State>,
    changed: Condvar,
}
#[derive(Default, Debug)]
struct State {
    bytes: VecDeque<u8>,
    no_reader: bool,
    no_writer: bool,
}
impl Pipe {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn end(&self, reader: bool) {
        let mut state = self.lock();
        if reader {
            state.no_reader = true;
        } else {
            state.no_writer = true;
        }
        drop(state);
        self.changed.notify_all();
    }
}

#[derive(Default, Debug, Clone, Copy)]
struct Options {
    read: Option<Duration>,
    write: Option<Duration>,
    nonblocking: bool,
}

/// Shared by every clone of one end; the last one to drop closes it.
#[derive(Debug)]
struct End {
    incoming: Arc<Pipe>,
    outgoing: Arc<Pipe>,
    options: Mutex<Options>,
}
impl Drop for End {
    fn drop(&mut self) {
        self.incoming.end(true);
        self.outgoing.end(false);
    }
}

#[derive(Debug)]
pub struct UnixStream(Arc<End>);

impl UnixStream {
    pub fn pair() -> io::Result<(Self, Self)> {
        let (one, two) = (Arc::new(Pipe::default()), Arc::new(Pipe::default()));
        let end = |incoming: &Arc<Pipe>, outgoing: &Arc<Pipe>| {
            Self(Arc::new(End {
                incoming: incoming.clone(),
                outgoing: outgoing.clone(),
                options: Mutex::default(),
            }))
        };
        Ok((end(&one, &two), end(&two, &one)))
    }
    pub fn connect<P: AsRef<std::path::Path>>(_: P) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self(self.0.clone()))
    }
    fn options(&self) -> MutexGuard<'_, Options> {
        self.0
            .options
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        if timeout == Some(Duration::ZERO) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.options().read = timeout;
        Ok(())
    }
    pub fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        if timeout == Some(Duration::ZERO) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.options().write = timeout;
        Ok(())
    }
    pub fn read_timeout(&self) -> io::Result<Option<Duration>> {
        Ok(self.options().read)
    }
    pub fn set_nonblocking(&self, on: bool) -> io::Result<()> {
        self.options().nonblocking = on;
        Ok(())
    }
    pub fn shutdown(&self, how: Shutdown) -> io::Result<()> {
        if matches!(how, Shutdown::Read | Shutdown::Both) {
            self.0.incoming.end(true);
        }
        if matches!(how, Shutdown::Write | Shutdown::Both) {
            self.0.outgoing.end(false);
        }
        Ok(())
    }
    /// A read would not wait.
    pub fn readable(&self) -> bool {
        let state = self.0.incoming.lock();
        !state.bytes.is_empty() || state.no_writer || state.no_reader
    }
    pub fn take_error(&self) -> io::Result<Option<io::Error>> {
        Ok(None)
    }
    fn wait<'a>(
        pipe: &'a Pipe,
        state: MutexGuard<'a, State>,
        nonblocking: bool,
        deadline: Option<Instant>,
    ) -> io::Result<MutexGuard<'a, State>> {
        if nonblocking {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        match deadline {
            None => Ok(pipe
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner)),
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::ErrorKind::WouldBlock.into());
                }
                Ok(pipe
                    .changed
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0)
            }
        }
    }
}

impl Read for &UnixStream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let options = *self.options();
        let deadline = options.read.map(|limit| Instant::now() + limit);
        let pipe = &self.0.incoming;
        let mut state = pipe.lock();
        loop {
            if !state.bytes.is_empty() {
                let count = state.bytes.read(out)?;
                drop(state);
                pipe.changed.notify_all();
                return Ok(count);
            }
            if state.no_writer || state.no_reader {
                return Ok(0);
            }
            state = UnixStream::wait(pipe, state, options.nonblocking, deadline)?;
        }
    }
}
impl Write for &UnixStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let options = *self.options();
        let deadline = options.write.map(|limit| Instant::now() + limit);
        let pipe = &self.0.outgoing;
        let mut state = pipe.lock();
        loop {
            if state.no_reader || state.no_writer {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let room = CAPACITY.saturating_sub(state.bytes.len());
            if room > 0 {
                let count = room.min(bytes.len());
                state.bytes.extend(bytes.iter().take(count));
                drop(state);
                pipe.changed.notify_all();
                return Ok(count);
            }
            state = UnixStream::wait(pipe, state, options.nonblocking, deadline)?;
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Read for UnixStream {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        (&*self).read(out)
    }
}
impl Write for UnixStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
