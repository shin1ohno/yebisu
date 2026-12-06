//! Diagnostic (PR #324): the test process's thread count and the private
//! peers still alive, written straight to stderr every 5 s so a passing run
//! shows them too. A peer is named by the test thread that started it.
use std::{
    collections::{BTreeMap, HashMap},
    io::Write,
    sync::{
        Mutex, Once,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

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
