//! Fakes of the ET client for host tests: a session control that answers
//! as told and counts its kills, and a client that runs the bootstrap it is
//! handed, as the real one does, before it starts or fails.
use super::{
    registry::{CurrentRevisions, Revisions},
    seam::{Link, Plan, Start, Started, Watch},
};
use std::{
    net::SocketAddrV4,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// A session control.
pub(crate) struct FakeLink {
    pub(crate) alive: AtomicBool,
    pub(crate) checks: AtomicUsize,
    pub(crate) kills: AtomicUsize,
    /// The session's watch refused a reconnection.
    pub(crate) refused: AtomicBool,
    /// The session ended on its own error.
    pub(crate) failed: AtomicBool,
}

impl FakeLink {
    pub(crate) fn new(alive: bool) -> Arc<Self> {
        Arc::new(Self {
            alive: AtomicBool::new(alive),
            checks: AtomicUsize::new(0),
            kills: AtomicUsize::new(0),
            refused: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        })
    }

    pub(crate) fn kills(&self) -> usize {
        self.kills.load(Ordering::Acquire)
    }

    pub(crate) fn checks(&self) -> usize {
        self.checks.load(Ordering::Acquire)
    }
}

impl Link for FakeLink {
    fn check_now(&self) -> bool {
        self.checks.fetch_add(1, Ordering::AcqRel);
        self.alive.load(Ordering::Acquire)
    }

    fn kill(&self) {
        self.kills.fetch_add(1, Ordering::AcqRel);
    }

    fn refused(&self) -> bool {
        self.refused.load(Ordering::Acquire)
    }

    fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

/// A session's stream between connections: no bytes yet, input buffered;
/// it reads its end once the session ended on its own error, as
/// yebisu-et's stream does. A refusal changes nothing here: yebisu-et keeps
/// such a session waiting.
pub(crate) struct Waiting(pub(crate) Arc<FakeLink>);

impl std::io::Read for Waiting {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        if self.0.failed.load(Ordering::Acquire) {
            return Ok(0);
        }
        Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
    }
}

impl std::io::Write for Waiting {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a fake start was handed.
pub(crate) struct Seen {
    pub(crate) address: SocketAddrV4,
    pub(crate) command: String,
    pub(crate) disconnect_timeout: Duration,
}

/// What happens while a start runs (`FakeClient::meanwhile`).
type Meanwhile = Box<dyn FnOnce() + Send>;

/// A client whose start succeeds with `link`, or fails when `fails`.
pub(crate) struct FakeClient {
    pub(crate) link: Arc<FakeLink>,
    pub(crate) fails: bool,
    pub(crate) seen: Mutex<Vec<Seen>>,
    pub(crate) watch: Mutex<Option<Arc<dyn Watch>>>,
    meanwhile: Mutex<Option<Meanwhile>>,
}

/// The command the fake runs over the bootstrap channel.
pub(crate) const BOOTSTRAP_COMMAND: &str = "fake-etterminal";

impl FakeClient {
    pub(crate) fn new(link: Arc<FakeLink>, fails: bool) -> Self {
        Self {
            link,
            fails,
            seen: Mutex::new(Vec::new()),
            watch: Mutex::new(None),
            meanwhile: Mutex::new(None),
        }
    }

    /// Runs `action` inside the next start, after its bootstrap and before
    /// the start returns: something that happens while a dial runs.
    pub(crate) fn meanwhile(&self, action: impl FnOnce() + Send + 'static) {
        *self
            .meanwhile
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Box::new(action));
    }

    pub(crate) fn starts(&self) -> usize {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// The watch of the last successful start.
    pub(crate) fn watch(&self) -> Option<Arc<dyn Watch>> {
        self.watch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Start for FakeClient {
    fn start(&self, plan: Plan) -> crate::Result<Started> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Seen {
                address: plan.address,
                command: plan.command.clone(),
                disconnect_timeout: plan.disconnect_timeout,
            });
        let _channel = (plan.bootstrap)(BOOTSTRAP_COMMAND)?;
        let meanwhile = self
            .meanwhile
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(action) = meanwhile {
            action();
        }
        if self.fails {
            return Err(crate::Error::Ssh("fake ET start failed".into()));
        }
        *self.watch.lock().unwrap_or_else(PoisonError::into_inner) = Some(plan.watch);
        let link: Arc<dyn Link> = self.link.clone();
        Ok(Started {
            stream: Box::new(Waiting(self.link.clone())),
            link,
        })
    }
}

/// Revisions a test changes: the owner's, as `Guard` reads them. A clone
/// shares them.
#[derive(Clone)]
pub(crate) struct FakeRevisions(Arc<Mutex<Option<Revisions>>>);

impl FakeRevisions {
    pub(crate) fn new(revisions: Revisions) -> Self {
        Self(Arc::new(Mutex::new(Some(revisions))))
    }

    pub(crate) fn set(&self, revisions: Option<Revisions>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = revisions;
    }

    pub(crate) fn reader(&self) -> CurrentRevisions {
        let shared = self.0.clone();
        Box::new(move || *shared.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
