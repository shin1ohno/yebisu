//! The one thread that asks hosts for changes. It starts with the first tap
//! on Changes and then waits; it never polls a host. At most one listing and
//! one file wait for it: a newer request replaces a waiting one and stops a
//! running one of its kind. The UI thread only leaves requests and takes
//! answers, and the lock is never held while a command runs.
use super::{
    Error,
    diff::{self, Diff},
    host::{self, Run, Wanted},
    listing::{self, Listing},
};
use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    List { folder: String },
    File(Wanted),
}

#[derive(Clone, Debug)]
pub(crate) struct Request {
    /// Never used twice, so a late answer finds nobody waiting for it.
    pub(crate) id: u64,
    pub(crate) host: String,
    pub(crate) ask: Ask,
}

#[derive(Debug)]
pub(crate) enum Found {
    List(Result<Listing, Error>),
    File(Result<Diff, Error>),
}

#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) id: u64,
    pub(crate) found: Found,
}

/// One kind's request, its stop flag while it runs, and its answer.
#[derive(Default)]
struct Slot {
    waiting: Option<Request>,
    running: Option<Arc<AtomicBool>>,
    answer: Option<Answer>,
}

impl Slot {
    fn clear(&mut self) {
        self.waiting = None;
        self.answer = None;
        if let Some(stop) = &self.running {
            stop.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
struct Desk {
    list: Slot,
    file: Slot,
    closed: bool,
}

impl Desk {
    fn slot(&mut self, ask: &Ask) -> &mut Slot {
        match ask {
            Ask::List { .. } => &mut self.list,
            Ask::File(_) => &mut self.file,
        }
    }
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    wake: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The UI's side. Dropping it stops the thread.
pub(crate) struct Worker(Arc<Shared>);

impl Worker {
    pub(crate) fn start(run: Run) -> Result<Self, Error> {
        let shared = Arc::new(Shared::default());
        let own = Arc::clone(&shared);
        thread::Builder::new()
            .name("yebisu-changes".into())
            .spawn(move || serve(&own, &run))
            .map_err(|_| Error::Worker)?;
        Ok(Self(shared))
    }

    pub(crate) fn ask(&self, request: Request) {
        let mut desk = self.0.desk();
        let slot = desk.slot(&request.ask);
        slot.clear();
        slot.waiting = Some(request);
        self.0.wake.notify_one();
    }

    /// Stops the running file request and forgets a waiting one.
    pub(crate) fn drop_file(&self) {
        self.0.desk().file.clear();
    }

    /// Stops everything; the thread stays for the next request.
    pub(crate) fn stop(&self) {
        let mut desk = self.0.desk();
        desk.list.clear();
        desk.file.clear();
    }

    pub(crate) fn take(&self) -> Vec<Answer> {
        let mut desk = self.0.desk();
        [desk.list.answer.take(), desk.file.answer.take()]
            .into_iter()
            .flatten()
            .collect()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
        self.0.desk().closed = true;
        self.0.wake.notify_one();
    }
}

fn serve(shared: &Shared, run: &Run) {
    while let Some((request, stop)) = next(shared) {
        let found = answer(&request, run, &stop);
        let mut desk = shared.desk();
        let slot = desk.slot(&request.ask);
        slot.running = None;
        if !stop.load(Ordering::Acquire) {
            slot.answer = Some(Answer {
                id: request.id,
                found,
            });
        }
    }
}

/// The next request, a listing first; `None` once the app dropped its side.
fn next(shared: &Shared) -> Option<(Request, Arc<AtomicBool>)> {
    let mut desk = shared.desk();
    loop {
        if desk.closed {
            return None;
        }
        let Desk { list, file, .. } = &mut *desk;
        for slot in [list, file] {
            if let Some(request) = slot.waiting.take() {
                let stop = Arc::new(AtomicBool::new(false));
                slot.running = Some(Arc::clone(&stop));
                return Some((request, stop));
            }
        }
        desk = shared
            .wake
            .wait(desk)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

fn answer(request: &Request, run: &Run, stop: &AtomicBool) -> Found {
    let stopped = || stop.load(Ordering::Acquire);
    let output = |command: Result<String, Error>| run(&request.host, &command?, &stopped);
    match &request.ask {
        Ask::List { folder } => Found::List(
            output(host::list_command(folder)).and_then(|output| listing::parse(&output)),
        ),
        Ask::File(file) => Found::File(
            output(host::diff_command(file)).and_then(|output| diff::parse(&output, &file.path)),
        ),
    }
}
