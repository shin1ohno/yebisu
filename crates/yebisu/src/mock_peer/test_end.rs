//! Test builds only: a private peer (mock_peer.rs, core_mock.rs) ends when
//! the test that started it ends.
//!
//! gpui-pre's test teardown calls `App::quit` (gpui-pre-macros test.rs), which
//! the test platform ignores, so `TestAppContext::quit` never frees the
//! `VisualTestContext` that `add_window_view` leaks. The app, and the client in
//! a window's view, outlive the test, and so do the peer and client threads: a
//! Herdr 1 peer until its 300 s read timeout, a Herdr 2 peer for good. A
//! 226 s `cargo test` on the 3-CPU macOS runner reached 2047 threads, and
//! macOS refuses a task's 2048th thread (kern.num_taskthreads), so the late
//! tests failed to start a peer with "os error 35" (PR #324).
//!
//! libtest runs each test on its own thread, named after the test, and that
//! thread's locals are dropped when the test ends. Each peer started on such a
//! thread is shut down then, which ends the peer thread and, at end of file,
//! the client's threads. The copy of the peer's socket kept for that is
//! released as soon as the peer thread ends, so a peer that hangs up during
//! the test still closes its socket at once.
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    io::Write,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// A copy of a peer's end of the socket, while the peer thread runs.
type Socket = Arc<Mutex<Option<UnixStream>>>;

/// The peers the current test thread started, shut down when it ends.
struct Started(RefCell<Vec<Socket>>);

impl Drop for Started {
    fn drop(&mut self) {
        for socket in self.0.get_mut().drain(..) {
            if let Ok(mut socket) = socket.lock()
                && let Some(peer) = socket.take()
            {
                let _ = peer.shutdown(Shutdown::Both);
            }
        }
    }
}

thread_local! {
    static STARTED: Started = const { Started(RefCell::new(Vec::new())) };
}

/// Held by the peer thread: dropping it (the thread ending) releases the copy
/// of the socket, so the socket closes when the peer's own end is dropped.
pub(crate) struct Peer(Option<Socket>);

impl Drop for Peer {
    fn drop(&mut self) {
        if let Some(socket) = &self.0
            && let Ok(mut socket) = socket.lock()
        {
            drop(socket.take());
        }
    }
}

/// Shuts PEER (the peer's end of the socket) down when the current thread
/// ends, if it is a libtest test thread (named after a test path) and the peer
/// thread still runs; a peer started on any other thread ends as before. The
/// peer thread holds the returned guard.
pub(crate) fn close_at_test_end(peer: &UnixStream) -> Peer {
    let test = std::thread::current()
        .name()
        .is_some_and(|name| name.contains("::"));
    if !test {
        return Peer(None);
    }
    let Ok(copy) = peer.try_clone() else {
        return Peer(None);
    };
    let socket: Socket = Arc::new(Mutex::new(Some(copy)));
    let registered = STARTED.try_with(|started| started.0.borrow_mut().push(socket.clone()));
    Peer(registered.is_ok().then_some(socket))
}

/// Diagnostic (PR #324): `close_at_test_end`, and a census of the process's
/// threads and live peers, written straight to stderr every 5 s.
pub(crate) fn started(kind: &'static str, peer: &UnixStream) -> (Peer, Live) {
    (close_at_test_end(peer), Live::start(kind))
}

/// Each live peer: its kind, the test thread that started it, and when.
type Peers = HashMap<u64, (&'static str, String, Instant)>;

static LIVE: Mutex<Option<Peers>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);
static CENSUS: Once = Once::new();
const OLD: Duration = Duration::from_secs(20);

/// One live peer thread; dropping it (the thread ending) forgets it.
pub(crate) struct Live(u64);

impl Live {
    pub(crate) fn start(kind: &'static str) -> Self {
        CENSUS.call_once(|| {
            let started = Instant::now();
            let spawned = std::thread::Builder::new()
                .name("peer-census".into())
                .spawn(move || {
                    write(&format!("peer census limits: {}", limits()));
                    loop {
                        std::thread::sleep(Duration::from_secs(5));
                        write(&line(started));
                    }
                });
            if let Err(error) = spawned {
                write(&format!("peer census did not start: {error}"));
            }
        });
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let creator = std::thread::current().name().unwrap_or("?").to_owned();
        if let Ok(mut live) = LIVE.lock() {
            live.get_or_insert_with(HashMap::new)
                .insert(id, (kind, creator, Instant::now()));
        }
        Self(id)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if let Ok(mut live) = LIVE.lock()
            && let Some(live) = live.as_mut()
        {
            live.remove(&self.0);
        }
    }
}

fn write(line: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{line}");
}

fn line(started: Instant) -> String {
    let (live, old) = match LIVE.lock() {
        Ok(live) => {
            let mut kinds = BTreeMap::<&str, usize>::new();
            let mut old = BTreeMap::<String, usize>::new();
            for (kind, creator, at) in live.iter().flat_map(HashMap::values) {
                *kinds.entry(*kind).or_default() += 1;
                if at.elapsed() >= OLD {
                    *old.entry(format!("{kind} {creator}")).or_default() += 1;
                }
            }
            (format!("{kinds:?}"), old)
        }
        Err(_) => ("poisoned".into(), BTreeMap::new()),
    };
    let older: usize = old.values().sum();
    let mut by_test: Vec<_> = old.into_iter().collect();
    by_test.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let top: Vec<String> = by_test
        .iter()
        .take(25)
        .map(|(test, count)| format!("{test} x{count}"))
        .collect();
    format!(
        "peer census +{:.0}s: threads={} started={} live={live} older_than_20s={older}: {}",
        started.elapsed().as_secs_f64(),
        threads().map_or_else(|| "?".into(), |n| n.to_string()),
        NEXT.load(Ordering::Relaxed) - 1,
        top.join(", ")
    )
}

/// This process's thread count: /proc on Linux, `ps -M` on macOS.
fn threads() -> Option<usize> {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        return status
            .lines()
            .find_map(|line| line.strip_prefix("Threads:"))
            .and_then(|n| n.trim().parse().ok());
    }
    let output = std::process::Command::new("ps")
        .args(["-M", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .count()
            .saturating_sub(1),
    )
}

fn limits() -> String {
    let sysctl = |name: &str| {
        std::process::Command::new("sysctl")
            .args(["-n", name])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .unwrap_or_default()
    };
    let ulimit = std::process::Command::new("sh")
        .args(["-c", "ulimit -u"])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default();
    format!(
        "kern.num_taskthreads={} kern.num_threads={} ulimit_u={ulimit} cpus={}",
        sysctl("kern.num_taskthreads"),
        sysctl("kern.num_threads"),
        std::thread::available_parallelism().map_or(0, usize::from)
    )
}
