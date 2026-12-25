//! One discovery connection for each host. Every Herdr 2 session of a host
//! wants the host's list of spaces every 5 s; a connection for each list would
//! read the Keychain, sign in and start the login shell each time, for each
//! session (issue 2103). So the sessions of a host share one [`Feed`]: a worker
//! holds one exec stream on which `discover.py` prints the lists, and keeps the
//! latest answer for them. It connects again only when that stream ended, and
//! ends with its last session.
use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak},
    time::{Duration, Instant},
};

/// Ends one list on the stream (`discover.py`).
const NEXT: &[u8] = b"\n\"next\"\n";
/// More than one list and a startup file's greeting before the first.
const MOST: usize = 64 * 1024;
/// From the connect to the first list: the sign-in and the login shell.
const FIRST: Duration = Duration::from_secs(15);
/// Between two lists: the period of 5 s and time for the answers.
const LATER: Duration = Duration::from_secs(8);
/// Before the next connect after a stream that ended.
const RETRY: Duration = Duration::from_secs(5);

/// A host's answer: its list, or `None` when it could not be read.
pub(super) type Answer = Option<Arc<[u8]>>;

#[derive(Default)]
struct State {
    /// Counts answers, so a reader never takes one twice.
    count: u64,
    latest: Answer,
    /// A session that just joined wants a list made after it did.
    wanted: bool,
}

#[derive(Default)]
pub(super) struct Feed {
    state: Mutex<State>,
    changed: Condvar,
}

impl Feed {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, answer: Option<Vec<u8>>) {
        let mut state = self.state();
        state.count += 1;
        state.latest = answer.map(Arc::from);
        drop(state);
        self.changed.notify_all();
    }

    fn take_wanted(&self) -> bool {
        std::mem::take(&mut self.state().wanted)
    }
}

/// One session's place at its host's feed.
pub(super) struct Reader {
    feed: Arc<Feed>,
    seen: u64,
}

impl Reader {
    /// Joins a feed that runs. Its latest list may lack a space made since,
    /// whose layout would then be taken for one that is gone: the reader waits
    /// for the next one and asks for it now.
    fn join(feed: Arc<Feed>) -> Self {
        let mut state = feed.state();
        let seen = state.count;
        state.wanted = true;
        drop(state);
        Self { feed, seen }
    }

    /// The next answer, waiting at most `wait` for it. Blocks: call it off the
    /// UI thread.
    pub(super) fn next(&mut self, wait: Duration) -> Option<Answer> {
        let seen = self.seen;
        let (state, _) = self
            .feed
            .changed
            .wait_timeout_while(self.feed.state(), wait, |state| state.count == seen)
            .unwrap_or_else(PoisonError::into_inner);
        if state.count == seen {
            return None;
        }
        self.seen = state.count;
        Some(state.latest.clone())
    }
}

/// The feeds that run, by host.
#[derive(Default)]
pub(super) struct Feeds(Mutex<BTreeMap<String, Weak<Feed>>>);

impl Feeds {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Joins `host`'s feed; `start` runs the worker of one that is new.
    pub(super) fn join(
        &self,
        host: &str,
        start: impl FnOnce(Weak<Feed>) -> io::Result<()>,
    ) -> io::Result<Reader> {
        let mut feeds = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        feeds.retain(|_, feed| feed.strong_count() > 0);
        if let Some(feed) = feeds.get(host).and_then(Weak::upgrade) {
            return Ok(Reader::join(feed));
        }
        let feed = Arc::new(Feed::default());
        start(Arc::downgrade(&feed))?;
        feeds.insert(host.to_owned(), Arc::downgrade(&feed));
        Ok(Reader { feed, seen: 0 })
    }
}

/// The clock of a worker: the system's, or a test's.
pub(super) trait Clock {
    fn now(&self) -> Instant;
    fn sleep(&self, time: Duration);
}

#[cfg_attr(test, allow(dead_code))]
pub(super) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// A feed's worker: reads lists from the stream `open` gives until no session
/// reads the feed. `open`'s stream must time its reads out soon. Blocks.
pub(super) fn run<S: Read + Write>(
    feed: &Weak<Feed>,
    clock: &impl Clock,
    mut open: impl FnMut() -> Option<S>,
) {
    while feed.strong_count() > 0 {
        if let Some(feed) = feed.upgrade() {
            // The new stream's first list is made after this.
            feed.take_wanted();
        }
        if let Some(stream) = open() {
            follow(feed, clock, stream);
        }
        if let Some(feed) = feed.upgrade() {
            feed.publish(None);
        }
        let ended = clock.now();
        while clock.now().saturating_duration_since(ended) < RETRY {
            // A session that joined has just reached the host.
            if feed
                .upgrade()
                .is_none_or(|feed| std::mem::take(&mut feed.state().wanted))
            {
                break;
            }
            clock.sleep(Duration::from_millis(100));
        }
    }
}

/// Publishes the lists of one stream until it ends, is late or prints what is
/// no list.
fn follow(feed: &Weak<Feed>, clock: &impl Clock, mut stream: impl Read + Write) {
    let mut held = Vec::new();
    let mut chunk = [0; 8192];
    let mut late = clock.now() + FIRST;
    loop {
        // Only for a moment: the feed ends with its last reader.
        let Some(feed) = feed.upgrade() else {
            return;
        };
        if feed.take_wanted() && stream.write_all(b"\n").is_err() {
            return;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(count) => held.extend_from_slice(chunk.get(..count).unwrap_or_default()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return,
        }
        while let Some(end) = held.windows(NEXT.len()).position(|bytes| bytes == NEXT) {
            let rest = held.split_off(end + NEXT.len());
            held.truncate(end);
            feed.publish(Some(std::mem::replace(&mut held, rest)));
            late = clock.now() + LATER;
        }
        if held.len() > MOST || clock.now() >= late {
            return;
        }
    }
}

#[cfg(test)]
#[path = "discovery_feed_tests.rs"]
mod tests;
