//! The thread that is a practice host. Everything that happens to a host (a
//! dial, a message from the app, an act of the session) is a letter in one
//! bounded queue, read by one thread, so what the host did and what it
//! received are recorded in the order in which they took effect.
//!
//! Each connection has one more thread, which only reads. Both end with the
//! host; a connection's reader also ends when either side closes the socket.
use std::{
    io::{self, BufReader, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};
use yebisu_check::catalog::Act;

/// Letters waiting for a host. Readers wait when it is full; the session's
/// thread never does.
const QUEUE: usize = 256;
/// How long the app may leave a full socket unread before it counts as gone.
const WRITE_LIMIT: Duration = Duration::from_secs(5);
/// How long a dial waits for the host's thread.
const DIAL_LIMIT: Duration = Duration::from_secs(5);

/// The host's count of its connections. It begins at the clock's milliseconds,
/// so it also grows over a relaunch, which starts the hosts anew.
pub(super) type LinkId = u64;

/// How long a dial that the host takes still lasts.
type Taken = Option<Slow>;

/// Holds dials back as long as it is there, so none outlives the order that made
/// it slow.
#[derive(Default)]
pub(super) struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    /// What a dial waits for that comes now.
    pub(super) fn hold(&self, rest: Duration) -> Slow {
        Slow {
            until: Instant::now() + rest,
            gate: self.0.clone(),
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        let (open, waits) = &*self.0;
        *open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        waits.notify_all();
    }
}

/// A dial that takes longer.
pub(super) struct Slow {
    until: Instant,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl Slow {
    fn wait(&self) {
        let (open, waits) = &*self.gate;
        let open = open.lock().unwrap_or_else(PoisonError::into_inner);
        let rest = self.until.saturating_duration_since(Instant::now());
        // A poisoned lock ends the wait as well: the host is gone.
        drop(waits.wait_timeout_while(open, rest, |open| !*open));
    }
    fn is_over(&self) -> bool {
        let open = self.gate.0.lock().unwrap_or_else(PoisonError::into_inner);
        *open || Instant::now() >= self.until
    }
}

/// How often a dial of the app looks whether it may go on.
const LOOK: Duration = Duration::from_millis(20);

/// The app's end of a connection that the host took.
pub(super) struct Dialed {
    app: UnixStream,
    slow: Slow,
}

impl Dialed {
    /// The connection, once the dial is over. The caller's own thread waits, so
    /// the host goes on meanwhile, and ends when the session does.
    pub(super) fn wait(self) -> UnixStream {
        self.slow.wait();
        self.app
    }

    /// The same for the app itself: no thread waits, so in a test, where there is only
    /// one, the hand goes on meanwhile.
    pub(super) async fn ready(self, executor: &gpui::BackgroundExecutor) -> UnixStream {
        while !self.slow.is_over() {
            executor.timer(LOOK).await;
        }
        self.app
    }
}

enum Letter<M> {
    Dial(UnixStream, SyncSender<Taken>),
    Message(LinkId, M),
    Gone(LinkId),
    Act(Act),
    /// Wakes the thread to see that it should stop.
    Stop,
}

/// A Herdr behind the letters.
pub(super) trait Daemon: Send + 'static {
    type Message: Send + 'static;
    /// Reads one message, on the connection's thread. What cannot be read as
    /// a message is one too, so it is recorded; only a closed socket ends it.
    fn read(first: bool, stream: &mut BufReader<UnixStream>) -> io::Result<Self::Message>;
    /// Whether the host takes the connection, and how long that lasts.
    fn dialed(&mut self, link: Link) -> Taken;
    fn message(&mut self, link: LinkId, message: Self::Message);
    /// The app closed the connection, or it was closed on the app.
    fn gone(&mut self, link: LinkId);
    fn act(&mut self, act: &Act);
    /// When `tick` next has something to do.
    fn due(&self) -> Option<Instant>;
    fn tick(&mut self, now: Instant);
}

/// The writing end of a connection. Dropping it closes the connection.
pub(super) struct Link {
    pub(super) id: LinkId,
    stream: UnixStream,
    /// What waits for [`Link::release`].
    held: Option<Vec<u8>>,
    /// Nothing more goes out, as from a machine that hangs.
    mute: bool,
}

impl Link {
    /// No link without the limit: macOS keeps only 8 KiB for a reader, so a
    /// write to an app that does not read would never return.
    pub(super) fn new(id: LinkId, stream: UnixStream) -> io::Result<Self> {
        stream.set_write_timeout(Some(WRITE_LIMIT))?;
        Ok(Self {
            id,
            stream,
            held: None,
            mute: false,
        })
    }
    pub(super) fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.held {
            _ if self.mute => {}
            Some(held) => held.extend_from_slice(bytes),
            None => self.stream.write_all(bytes)?,
        }
        Ok(())
    }
    /// Keeps the connection and sends nothing on it any more.
    pub(super) fn silence(&mut self) {
        self.mute = true;
    }
    /// Collects what is written from here on.
    pub(super) fn hold(&mut self) {
        self.held.get_or_insert_default();
    }
    /// Sends what was collected in one piece.
    pub(super) fn release(&mut self) -> io::Result<()> {
        let held = self.held.take().unwrap_or_default();
        self.stream.write_all(&held)
    }
    /// Ends the connection; its reader then reports it gone.
    pub(super) fn close(&self) {
        // An error means the app closed it first.
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

/// How the rest of the app reaches a host's thread.
pub(super) struct Host {
    post: Box<dyn Post>,
    stop: Arc<AtomicBool>,
    #[cfg(test)]
    thread: Option<std::thread::JoinHandle<()>>,
}

/// `SyncSender<Letter<M>>` without its message type.
trait Post: Send + Sync {
    fn dial(&self, stream: UnixStream, reply: SyncSender<Taken>) -> bool;
    fn act(&self, act: Act) -> bool;
    fn wake(&self);
}

impl<M: Send> Post for SyncSender<Letter<M>> {
    fn dial(&self, stream: UnixStream, reply: SyncSender<Taken>) -> bool {
        self.try_send(Letter::Dial(stream, reply)).is_ok()
    }
    fn act(&self, act: Act) -> bool {
        self.try_send(Letter::Act(act)).is_ok()
    }
    fn wake(&self) {
        // A full queue wakes the thread as well.
        let _ = self.try_send(Letter::Stop);
    }
}

impl Host {
    pub(super) fn start<D: Daemon>(name: &str, daemon: D) -> io::Result<Self> {
        let (post, letters) = sync_channel(QUEUE);
        let stop = Arc::new(AtomicBool::new(false));
        let own = Desk {
            name: name.to_owned(),
            daemon,
            post: post.clone(),
            next: clock(),
        };
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name(format!("practice-{name}"))
            .spawn(move || own.serve(&letters, &stopped))?;
        // Nothing waits for it in the app: its owner may be the UI thread.
        #[cfg(not(test))]
        drop(thread);
        Ok(Self {
            post: Box::new(post),
            stop,
            #[cfg(test)]
            thread: Some(thread),
        })
    }

    /// The app's end of a new connection, or `None` when the host is away.
    /// Waits for the host's thread: never call it on the UI thread.
    pub(super) fn dial(&self) -> io::Result<Option<Dialed>> {
        let (app, host) = UnixStream::pair()?;
        let (reply, answer) = sync_channel(1);
        let asked = self.post.dial(host, reply);
        let taken = asked.then(|| answer.recv_timeout(DIAL_LIMIT).ok().flatten());
        Ok(taken.flatten().map(|slow| Dialed { app, slow }))
    }

    /// Hands an act over without waiting; `false` when the queue is full.
    pub(super) fn act(&self, act: Act) -> bool {
        self.post.act(act)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.post.wake();
        // The next test's tape must not get this host's last events.
        #[cfg(test)]
        if let Some(thread) = self.thread.take() {
            let limit = Instant::now() + Duration::from_secs(30);
            while !thread.is_finished() && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(1));
            }
            let ended = thread.is_finished() && thread.join().is_ok();
            assert!(ended || std::thread::panicking(), "the host goes on");
        }
    }
}

struct Desk<D: Daemon> {
    name: String,
    daemon: D,
    post: SyncSender<Letter<D::Message>>,
    next: LinkId,
}

impl<D: Daemon> Desk<D> {
    fn serve(mut self, letters: &Receiver<Letter<D::Message>>, stop: &AtomicBool) {
        loop {
            let letter = match self.daemon.due() {
                None => letters.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(due) => letters.recv_timeout(due.saturating_duration_since(Instant::now())),
            };
            // What was still on its way belongs to no session any more.
            if stop.load(Ordering::Acquire) {
                return;
            }
            match letter {
                Ok(Letter::Dial(stream, reply)) => {
                    let taken = self.dialed(stream).unwrap_or_default();
                    // A dial that gave up waiting closed its end.
                    let _ = reply.try_send(taken);
                }
                Ok(Letter::Message(link, message)) => self.daemon.message(link, message),
                Ok(Letter::Gone(link)) => self.daemon.gone(link),
                Ok(Letter::Act(act)) => self.daemon.act(&act),
                Ok(Letter::Stop) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.daemon.tick(Instant::now());
        }
    }

    fn dialed(&mut self, stream: UnixStream) -> io::Result<Taken> {
        let id = self.next;
        let reading = stream.try_clone()?;
        let Some(slow) = self.daemon.dialed(Link::new(id, stream)?) else {
            return Ok(None);
        };
        self.next += 1;
        let post = self.post.clone();
        let started = std::thread::Builder::new()
            .name(format!("practice-{}-{id}", self.name))
            .spawn(move || {
                let mut stream = BufReader::new(reading);
                let mut first = true;
                while let Ok(message) = D::read(first, &mut stream) {
                    first = false;
                    if post.send(Letter::Message(id, message)).is_err() {
                        return;
                    }
                }
                let _ = post.send(Letter::Gone(id));
            });
        if started.is_err() {
            self.daemon.gone(id);
        }
        Ok(started.is_ok().then_some(slow))
    }
}

/// Milliseconds since 1970.
fn clock() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(1, |since| u64::try_from(since.as_millis()).unwrap_or(1))
}
