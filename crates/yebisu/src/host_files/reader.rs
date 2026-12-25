//! The worker that asks one host for its files, for one open sheet. Only the
//! newest question waits, it stops the one that runs, and an
//! answer counts only for the connection it was asked on.
use super::{Error, HostPath, MAX_FILE, listing::Listing, preview::Preview, script};
use std::{
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Every name twice, each as long as Linux lets one be.
const MAX_LISTING: usize = 2 * script::MAX_NAMES * 258;

/// What a command may take and print.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub(crate) timeout: Duration,
    pub(crate) output: usize,
}

/// How a command ended and what it printed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Output {
    pub(crate) code: Option<i32>,
    pub(crate) bytes: Vec<u8>,
}

/// Runs a script on a host: (host, script, bounds, cancelled). Blocks.
pub(crate) type Run =
    Arc<dyn Fn(&str, &str, Bounds, &dyn Fn() -> bool) -> Result<Output, Error> + Send + Sync>;

/// The connection a question belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    pub(crate) host: String,
    pub(crate) generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    File(HostPath),
    Folder(HostPath),
}

#[derive(Debug)]
pub(crate) enum Answer {
    File(Preview),
    Folder(Listing),
}

type Slot = Arc<Mutex<Option<(u64, Result<Answer, Error>)>>>;

/// The question that waits behind the one that runs; a newer one replaces it.
#[derive(Default)]
struct Next {
    ask: Mutex<Waiting>,
    changed: Condvar,
}

#[derive(Default)]
struct Waiting {
    ask: Option<(u64, Ask)>,
    /// The sheet is gone.
    closed: bool,
}

impl Next {
    fn set(&self, change: impl FnOnce(&mut Waiting)) {
        change(&mut self.ask.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_one();
    }

    /// Waits for a question; `None` once the sheet is gone.
    fn take(&self) -> Option<(u64, Ask)> {
        let waiting = self.ask.lock().unwrap_or_else(PoisonError::into_inner);
        let nothing = |waiting: &mut Waiting| waiting.ask.is_none() && !waiting.closed;
        let waiting = self.changed.wait_while(waiting, nothing);
        let mut waiting = waiting.unwrap_or_else(PoisonError::into_inner);
        waiting.ask.take().filter(|_| !waiting.closed)
    }
}

pub(crate) struct Reader {
    owner: Owner,
    next: Arc<Next>,
    /// The ticket that still counts; 0 for none.
    current: Arc<AtomicU64>,
    last: u64,
    waiting: bool,
    answer: Slot,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("owner", &self.owner)
            .field("waiting", &self.waiting)
            .finish_non_exhaustive()
    }
}

impl Reader {
    /// `None` when no thread can start.
    pub(crate) fn start(owner: Owner, run: Run) -> Option<Self> {
        let next = Arc::new(Next::default());
        let current = Arc::new(AtomicU64::new(0));
        let answer = Slot::default();
        let (host, ticket, slot) = (owner.host.clone(), current.clone(), answer.clone());
        let asks = next.clone();
        thread::Builder::new()
            .name("yebisu-host-files".into())
            .spawn(move || work(&host, &run, &asks, &ticket, &slot))
            .ok()?;
        Some(Self {
            owner,
            next,
            current,
            last: 0,
            waiting: false,
            answer,
        })
    }

    pub(crate) fn owner(&self) -> &Owner {
        &self.owner
    }

    /// Whether an answer is still on its way.
    pub(crate) fn waiting(&self) -> bool {
        self.waiting
    }

    /// Asks, and stops every question before this one.
    pub(crate) fn ask(&mut self, ask: Ask) {
        self.last += 1;
        self.current.store(self.last, Ordering::Release);
        self.waiting = true;
        let ticket = self.last;
        self.next.set(|waiting| waiting.ask = Some((ticket, ask)));
    }

    /// Stops what runs; its answer never arrives.
    pub(crate) fn cancel(&mut self) {
        self.current.store(0, Ordering::Release);
        self.waiting = false;
    }

    /// The answer, once. `now` is the connection shown now: an answer asked
    /// for on another one is refused.
    pub(crate) fn take(&mut self, now: &Owner) -> Option<Result<Answer, Error>> {
        if !self.waiting {
            return None;
        }
        if *now != self.owner {
            self.cancel();
            return Some(Err(Error::Changed));
        }
        let mut slot = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        let (ticket, answer) = slot.take()?;
        if ticket != self.current.load(Ordering::Acquire) {
            return None;
        }
        self.waiting = false;
        Some(answer)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.current.store(0, Ordering::Release);
        self.next.set(|waiting| waiting.closed = true);
    }
}

fn work(host: &str, run: &Run, asks: &Next, current: &AtomicU64, slot: &Slot) {
    while let Some((ticket, ask)) = asks.take() {
        let cancelled = || current.load(Ordering::Acquire) != ticket;
        if cancelled() {
            continue;
        }
        let answer = perform(host, run, ask, &cancelled);
        if !cancelled() {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some((ticket, answer));
        }
    }
}

fn perform(host: &str, run: &Run, ask: Ask, cancelled: &dyn Fn() -> bool) -> Result<Answer, Error> {
    let ran = |script: String, output: usize| {
        let bounds = Bounds {
            timeout: TIMEOUT,
            // What a login profile prints comes on top.
            output: output + 64 * 1024,
        };
        let output = run(host, &script, bounds, cancelled)?;
        script::answer(output.code, output.bytes)
    };
    match ask {
        Ask::File(path) => {
            let bytes = ran(script::read(&path), MAX_FILE + 1)?;
            // The script sends no more; a host may.
            if bytes.len() > MAX_FILE {
                return Err(Error::TooLarge);
            }
            Ok(Answer::File(Preview::build(path.name(), &bytes)))
        }
        Ask::Folder(path) => {
            let bytes = ran(script::list(&path), MAX_LISTING)?;
            Listing::parse(&bytes).map(Answer::Folder)
        }
    }
}

#[cfg(test)]
#[path = "reader_tests.rs"]
mod tests;
