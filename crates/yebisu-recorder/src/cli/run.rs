//! The daemon: puts the capture, the masks and the store together, and gives
//! signs of life.

use super::{background, complain};
use crate::{
    Error, Result,
    capture::{self, Capture, Clock, Wanted},
    config::Config,
    control::{self, Desk, Listener, Running},
    herdr1,
    mask::Rules,
    store::{Store, Surroundings, root::Root},
    text::Indexer,
};
use rustix::time::{ClockId, clock_gettime};
use signal_hook::consts::{SIGINT, SIGTERM};
use std::{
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
/// How long the search index and the import may take to end.
const LEAVE: Duration = Duration::from_secs(2);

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
        rules.clone(),
        Surroundings::real(clock.clone()),
    )?;
    store.set_text_sink(Box::new(Indexer::default()));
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
    let desk = Arc::new(Desk::default());
    let status = {
        let (store, config, running) = (store.clone(), config.clone(), running.clone());
        let desk = desk.clone();
        move || {
            let mut running = running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let progress = desk.progress.lock();
            running.import = progress.unwrap_or_else(PoisonError::into_inner).clone();
            control::status(&store, &config, running, control::now())
        }
    };
    // Recording matters more than being asked about it.
    let listener = Listener::start(store.clone(), stop.clone(), desk.clone(), status)
        .inspect_err(|error| complain(&format!("no status and no commands: {error}")))
        .ok();
    let start = |name: &str, work: Box<dyn FnOnce() + Send>| {
        let thread = thread::Builder::new().name(name.to_owned());
        thread.spawn(work).map_err(Error::io("recorder thread"))
    };
    let is_ready = Arc::new(AtomicBool::new(false));
    let house = {
        let (store, config) = (store.clone(), config.clone());
        let (is_ready, stop) = (is_ready.clone(), stop.clone());
        start(
            "house",
            Box::new(move || background::keep_house(&store, &config, &is_ready, &stop)),
        )?
    };
    let index = {
        let (store, stop) = (store.clone(), stop.clone());
        start(
            "index",
            Box::new(move || background::index(&store, &is_ready, &stop)),
        )?
    };
    let import = {
        let (store, stop) = (store.clone(), stop.clone());
        start(
            "import",
            Box::new(move || background::take_in(&store, &config, &rules, &desk, &stop)),
        )?
    };
    complain("recording");

    let mut beat = Instant::now() + FIRST_BEAT;
    let mut sleep = Sleep::now();
    // Each of the two is started again by nobody but the service manager.
    let runs = || {
        let old = old.as_ref();
        capture.is_running() && old.is_none_or(herdr1::Watch::is_running)
    };
    while !stop.load(Ordering::Relaxed) && runs() {
        let (rests, wall) = (Instant::now(), control::now());
        thread::sleep(TICK);
        if let Some((from, to)) = sleep.look() {
            store.slept(from, to);
        } else if rests.elapsed() > TICK + HELD_UP {
            store.stood(wall, control::now());
        }
        store.tick();
        if beat <= Instant::now() {
            store.beat();
            beat = Instant::now() + BEAT;
        }
        let mut running = running.lock().unwrap_or_else(PoisonError::into_inner);
        running.capture = capture.stats().into();
        if let Some(old) = &old {
            running.herdr1 = old.health();
        }
    }

    let from = control::now();
    stop.store(true, Ordering::Relaxed);
    let captured = capture.stop();
    let captured = captured.and(old.map_or(Ok(()), herdr1::Watch::stop));
    // A panic there was already printed, and it writes nothing by itself.
    let _ = house.join();
    // These may be in the middle of a file that takes half a minute. It ends with
    // this process, and the next start does it again.
    let patience = Instant::now() + LEAVE;
    while !(index.is_finished() && import.is_finished()) && Instant::now() < patience {
        thread::sleep(TICK);
    }
    store.stop(from);
    if let Some(listener) = listener {
        listener.stop();
    }
    complain("stopped");
    // The service manager starts it again after an error.
    captured
}

/// How much longer than it asked for the recorder may be away before that is told.
const HELD_UP: Duration = Duration::from_secs(2);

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
