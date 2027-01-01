//! What the UI thread and the workers share. The UI side only swaps pointers
//! and writes wishes; whatever takes time is in a worker, without a lock that
//! the UI needs.
use super::{
    News,
    search::{Found, hunt::Hunt},
    state::{Night, Run, State},
    store::{Bad, Store, disk::Disk, vault::Vault},
    sync::{link::Connector, plan::Plan},
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use yebisu_recall::{
    model::{HostId, Moment},
    report::FullReport,
    segment::Segment,
    sync::FileName,
};

/// What this part of the app stands on; tests bring their own.
#[derive(Clone)]
pub(crate) struct Parts {
    pub(crate) root: PathBuf,
    pub(crate) vault: Arc<dyn Vault>,
    pub(crate) disk: Arc<dyn Disk>,
    pub(crate) connector: Arc<dyn Connector>,
    pub(crate) limit: u64,
    /// Bytes of the disk that are left to others.
    pub(crate) reserve: u64,
    /// How long a host may take for its report before all else is fetched, and
    /// after that; and the pause after one that was cut off for the owner.
    pub(crate) patience: [Duration; 3],
    /// Between two looks at a host's list while its files are being fetched:
    /// what is gone must go soon, and what is new comes first.
    pub(crate) relist: Duration,
}

/// What [`Parts::relist`] is in the app.
pub(crate) const RELIST: Duration = Duration::from_secs(30);

/// What [`Parts::patience`] is in the app: a report of a common night takes a
/// second or two.
pub(crate) const PATIENCE: [Duration; 3] = [
    Duration::from_secs(20),
    Duration::from_secs(600),
    Duration::from_secs(120),
];
/// Queries remembered, and the bytes of a long one.
const MAX_RECENT: usize = 20;
pub(super) const MAX_RECENT_BYTES: usize = 200;

/// A report and when it came.
pub(crate) type Received = (Moment, Arc<FullReport>);

pub(crate) struct Shared {
    /// None in tests of the app that have nothing to do with recordings.
    pub(crate) parts: Option<Parts>,
    pub(crate) news: Arc<News>,
    plan: Mutex<Plan>,
    /// Told after every change of the plan that a worker may wait for.
    turn: Condvar,
    store: Mutex<Option<Arc<Store>>>,
    state: Mutex<Arc<State>>,
    night: Mutex<Option<Arc<Night>>>,
    pub(super) found: Mutex<Option<Arc<Found>>>,
    pub(crate) hunt: Hunt,
    recent: Mutex<Arc<[String]>>,
    pub(crate) reports: Mutex<BTreeMap<HostId, Received>>,
    /// Lines to hosts that are open.
    pub(crate) lines: AtomicUsize,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Shared")
    }
}

/// A panic elsewhere leaves whole values: each is replaced in one step.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// This iPad's clock.
pub(crate) fn now() -> Moment {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let since = since.unwrap_or_default().as_millis();
    Moment(u64::try_from(since).unwrap_or(u64::MAX))
}

impl Shared {
    pub(crate) fn new(parts: Option<Parts>) -> Self {
        let state = State {
            limit_bytes: parts.as_ref().map_or(0, |parts| parts.limit),
            ..State::default()
        };
        Self {
            parts,
            news: Arc::default(),
            plan: Mutex::default(),
            turn: Condvar::new(),
            store: Mutex::default(),
            state: Mutex::new(Arc::new(state)),
            night: Mutex::default(),
            found: Mutex::default(),
            hunt: Hunt::default(),
            recent: Mutex::default(),
            reports: Mutex::default(),
            lines: AtomicUsize::new(0),
        }
    }

    /// Reads or changes the plan. Nothing in `with` may take time.
    pub(crate) fn plan<T>(&self, with: impl FnOnce(&mut Plan) -> T) -> T {
        with(&mut lock(&self.plan))
    }

    /// Changes the plan and wakes who may wait for that.
    pub(crate) fn change<T>(&self, with: impl FnOnce(&mut Plan) -> T) -> T {
        let result = with(&mut lock(&self.plan));
        self.turn.notify_all();
        result
    }

    /// The screens should see what is new: the keeper publishes it.
    pub(crate) fn touch(&self) {
        self.change(|plan| plan.news = true);
    }

    /// Waits until `ready` gives something, at most `longest`.
    pub(crate) fn wait<T>(
        &self,
        longest: Duration,
        mut ready: impl FnMut(&mut Plan) -> Option<T>,
    ) -> Option<T> {
        let until = std::time::Instant::now() + longest;
        let mut plan = lock(&self.plan);
        loop {
            if let Some(found) = ready(&mut plan) {
                return Some(found);
            }
            let left = until.checked_duration_since(std::time::Instant::now())?;
            plan = self
                .turn
                .wait_timeout(plan, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.plan(|plan| plan.closed)
    }

    pub(crate) fn is_off(&self) -> bool {
        self.plan(|plan| plan.closed || plan.run == Run::Off)
    }

    /// The store, once the keeper has opened it.
    pub(crate) fn store(&self) -> Option<Arc<Store>> {
        lock(&self.store).clone()
    }

    pub(super) fn set_store(&self, store: Option<Arc<Store>>) {
        let ready = store.is_some();
        *lock(&self.store) = store;
        self.change(|plan| plan.ready = ready);
    }

    pub(crate) fn state(&self) -> Arc<State> {
        Arc::clone(&lock(&self.state))
    }

    pub(super) fn set_state(&self, state: State) {
        *lock(&self.state) = Arc::new(state);
        self.news.tell();
    }

    pub(crate) fn recent(&self) -> Arc<[String]> {
        Arc::clone(&lock(&self.recent))
    }

    /// Puts a query first; the keeper writes the list down.
    pub(crate) fn remember(&self, query: &str) {
        let query = query.trim();
        if query.is_empty() || query.len() > MAX_RECENT_BYTES {
            return;
        }
        {
            let mut recent = lock(&self.recent);
            let others = recent.iter().filter(|one| *one != query).cloned();
            let new = std::iter::once(query.to_owned()).chain(others);
            *recent = new.take(MAX_RECENT).collect();
        }
        self.change(|plan| plan.remember = true);
    }

    /// The list as it was kept. What was used since the start stays first.
    pub(super) fn set_recent(&self, kept: Vec<String>) {
        let mut recent = lock(&self.recent);
        let kept = kept.into_iter().filter(|one| !recent.contains(one));
        let all: Vec<String> = recent.iter().cloned().chain(kept).collect();
        *recent = all.into_iter().take(MAX_RECENT).collect();
    }

    pub(crate) fn night(&self) -> Option<Arc<Night>> {
        lock(&self.night).clone()
    }

    pub(super) fn set_night(&self, night: Night) {
        *lock(&self.night) = Some(Arc::new(night));
        self.news.tell();
    }

    /// A stored file did not read. One whose copy here is bad is dropped, and the
    /// sync fetches it again. Returns whether it is of no use now.
    pub(crate) fn unread(
        &self,
        store: &Store,
        id: HostId,
        name: &FileName,
        error: &crate::Error,
    ) -> bool {
        let bad = Bad::of(error);
        let is_out = bad.is_some_and(|bad| store.unread(id, name, bad).is_ok_and(|out| out));
        if is_out {
            crate::diagnostics::record(match bad {
                Some(Bad::Newer) => "recordings_file_newer",
                _ => "recordings_file_dropped",
            });
            self.touch();
        }
        is_out
    }

    /// Unpacks a stored segment.
    pub(crate) fn segment(
        &self,
        store: &Store,
        id: HostId,
        name: &FileName,
    ) -> crate::Result<Segment> {
        let read = store
            .read(id, name)
            .and_then(|bytes| Ok(Segment::decode(&bytes)?));
        read.inspect_err(|error| {
            self.unread(store, id, name, error);
        })
    }

    /// No line to a host is open any more: the app may be suspended.
    pub(crate) fn is_resting(&self) -> bool {
        self.lines.load(Ordering::Acquire) == 0
    }
}
