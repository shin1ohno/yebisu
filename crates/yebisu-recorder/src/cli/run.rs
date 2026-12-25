//! The daemon: puts the capture, the masks and the store together, and gives
//! signs of life.

use super::complain;
use crate::{
    Error, Result,
    capture::{self, Capture, Clock, Wanted},
    config::Config,
    control::{self, Listener, Running},
    herdr1,
    mask::Rules,
    store::{Store, Surroundings, root::Root},
};
use rustix::time::{ClockId, clock_gettime};
use signal_hook::consts::{SIGINT, SIGTERM};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::Moment;

const TICK: Duration = Duration::from_millis(200);
/// Signs of life; the first comes early, so that a crash soon after the start is
/// dated well.
const FIRST_BEAT: Duration = Duration::from_secs(5);
const BEAT: Duration = Duration::from_secs(30);
/// Looking for what is too old, and for segments that are not searchable yet.
const HOUSE: Duration = Duration::from_secs(5);
const KEEP: Duration = Duration::from_secs(600);
/// Segments taken into the search index at one time.
const TEXTS: usize = 16;

pub fn run(root: Root) -> Result<()> {
    // Early, so that a stop during the start is not a crash.
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGTERM, SIGINT] {
        signal_hook::flag::register(signal, stop.clone()).map_err(Error::io("signals"))?;
    }
    let config = Config::load(&root)?;
    // Without the key of the masks nothing is recorded.
    let rules = Arc::new(Rules::load(root.mask_key())?);
    let lock = root.lock_soon()?;
    let host = root.host();
    let clock: Clock = Arc::new(control::now);
    let store = Store::open(
        root,
        lock,
        &config,
        rules,
        Surroundings::real(clock.clone()),
    )?;
    let store = Arc::new(store);
    let since = control::now();
    store.begin(env!("CARGO_PKG_VERSION"))?;

    let exclude = config.exclude.clone();
    let wanted: Wanted = Arc::new(move |record| !exclude.applies(record, ""));
    let mut options = capture::Options::new(host);
    options.wanted = wanted.clone();
    options.clock = clock.clone();
    let capture = Capture::start(options, store.sinks())?;
    let old = herdr1::config_home().map(|config_home| {
        let options = herdr1::Options {
            host,
            config_home,
            wanted,
            clock,
            pace: herdr1::Pace::default(),
        };
        herdr1::Watch::start(options, store.sinks())
    });
    let old = old.transpose()?;

    let running = Arc::new(Mutex::new(Running {
        since,
        ..Running::default()
    }));
    let status = {
        let (store, config, running) = (store.clone(), config.clone(), running.clone());
        move || {
            let running = running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            control::status(&store, &config, running, control::now())
        }
    };
    // Recording matters more than being asked about it.
    let listener = Listener::start(store.clone(), stop.clone(), status)
        .inspect_err(|error| complain(&format!("no status and no commands: {error}")))
        .ok();
    let house = {
        let (store, stop) = (store.clone(), stop.clone());
        thread::Builder::new()
            .name("house".to_owned())
            .spawn(move || keep_house(&store, &config, &stop))
            .map_err(Error::io("recorder thread"))?
    };
    complain("recording");

    let mut beat = Instant::now() + FIRST_BEAT;
    let mut sleep = Sleep::now();
    while !stop.load(Ordering::Relaxed) && capture.is_running() {
        thread::sleep(TICK);
        if let Some((from, to)) = sleep.look() {
            store.slept(from, to);
        }
        store.tick();
        if beat <= Instant::now() {
            store.beat();
            beat = Instant::now() + BEAT;
        }
        let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
        running.capture = capture.stats().into();
        if let Some(old) = &old {
            let health = old.health().into_iter();
            running.herdr1 = health
                .map(|(name, health)| (name, health.problem))
                .collect();
        }
    }

    let from = control::now();
    stop.store(true, Ordering::Relaxed);
    let captured = capture.stop();
    let captured = captured.and(old.map_or(Ok(()), herdr1::Watch::stop));
    // A panic there was already printed, and it writes nothing by itself.
    let _ = house.join();
    store.stop(from);
    if let Some(listener) = listener {
        listener.stop();
    }
    complain("stopped");
    // The service manager starts it again after an error.
    captured
}

fn keep_house(store: &Store, config: &Config, stop: &AtomicBool) {
    let mut last = BTreeMap::new();
    // What stays wrong is said once, not every few seconds.
    let mut tell = |what: &'static str, result: Result<()>| {
        let why = result.err().map(|error| error.to_string());
        if let Some(why) = why
            .as_ref()
            .filter(|why| last.get(what) != Some(&Some((*why).clone())))
        {
            complain(&format!("{what}: {why}"));
        }
        last.insert(what, why);
    };
    tell("looking through the recordings", store.compare());
    let mut keep = Instant::now() + Duration::from_secs(60);
    let mut next = Instant::now() + HOUSE;
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(TICK);
        if next > Instant::now() {
            continue;
        }
        next = Instant::now() + HOUSE;
        tell("a forgotten recording", store.finish_forgetting());
        tell("the search index", store.feed_text(TEXTS).map(drop));
        if keep <= Instant::now() {
            keep = Instant::now() + KEEP;
            tell("removing old recordings", store.keep(config));
        }
    }
}

/// Notices that the host slept: one of its clocks goes on then, another does not.
struct Sleep {
    all: Duration,
    awake: Instant,
    wall: Moment,
}

impl Sleep {
    fn now() -> Self {
        // The clock that counts sleep has another name on every system.
        #[cfg(target_os = "linux")]
        let clock = ClockId::Boottime;
        #[cfg(not(target_os = "linux"))]
        let clock = ClockId::Monotonic;
        Self {
            all: Duration::try_from(clock_gettime(clock)).unwrap_or_default(),
            awake: Instant::now(),
            wall: control::now(),
        }
    }

    /// From when to when it slept since the last look.
    fn look(&mut self) -> Option<(Moment, Moment)> {
        let before = std::mem::replace(self, Self::now());
        let all = self.all.saturating_sub(before.all);
        let slept = all.saturating_sub(self.awake - before.awake) > Duration::from_secs(2);
        slept.then_some((before.wall, self.wall.max(before.wall)))
    }
}
