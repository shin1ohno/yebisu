use super::*;
use crate::{
    capture::{Known, Sink},
    herdr1::fake_tests::{Fake, Pane},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use yebisu_recall::model::{Event, Moment, TerminalUid};

struct Count(Arc<Mutex<Vec<Event>>>);

impl Sink for Count {
    fn known(&mut self, _: TerminalUid) -> crate::Result<Option<Known>> {
        Ok(None)
    }
    fn append(&mut self, _: TerminalUid, _: Moment, event: Event) -> crate::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
        Ok(())
    }
    fn ended(&mut self, _: TerminalUid) -> crate::Result<()> {
        Ok(())
    }
}

#[test]
fn only_versions_that_answer_are_asked() {
    for version in ["0.9.0", "0.9.5", "0.10.0-preview", "1.0"] {
        assert!(speaks(version), "{version}");
    }
    for version in ["0.8.2", "0.7.5", "", "herdr", "0"] {
        assert!(!speaks(version), "{version}");
    }
}

#[test]
fn a_watch_records_and_stops_at_once() {
    let mut pane = Pane::new("w1:p1", "term_1");
    pane.print("hello");
    let fake = Fake::new(vec![pane]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let options = Options {
        host: HostId([1; 16]),
        config_home: fake.dir.path().to_owned(),
        wanted: Arc::new(|_| true),
        clock: Arc::new(|| Moment(1_000_000)),
        pace: Pace::default(),
    };
    let mut names = Vec::new();
    let (told, asked) = crossbeam_channel::unbounded();
    let watch = Watch::start(
        options,
        Box::new(move |name| {
            names.push(name.to_owned());
            let _ = told.send(names.len());
            Ok(Box::new(Count(Arc::clone(&sink))))
        }),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let end = Instant::now() + Duration::from_secs(20);
    // The health is told at the end of a round.
    while watch.health().values().all(|health| health.events < 4) {
        assert!(Instant::now() < end, "nothing was recorded");
        thread::sleep(Duration::from_millis(20));
    }
    assert!(watch.is_running());
    let health = watch.health();
    assert_eq!(health["herdr1:default"].version, "0.9.5");
    assert_eq!(health["herdr1:default"].panes, 1);
    let started = Instant::now();
    watch.stop().unwrap_or_else(|e| panic!("{e}"));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(asked.try_iter().count(), 1, "one sink for one server");
}

/// Panics at its first event.
struct Broken(Arc<AtomicBool>, Count);

impl Sink for Broken {
    fn known(&mut self, uid: TerminalUid) -> crate::Result<Option<Known>> {
        self.1.known(uid)
    }
    fn append(&mut self, uid: TerminalUid, at: Moment, event: Event) -> crate::Result<()> {
        assert!(self.0.swap(true, Ordering::Relaxed), "a bug in a sink");
        self.1.append(uid, at, event)
    }
    fn ended(&mut self, uid: TerminalUid) -> crate::Result<()> {
        self.1.ended(uid)
    }
}

#[test]
fn a_session_that_failed_is_told_and_started_again() {
    let mut pane = Pane::new("w1:p1", "term_1");
    pane.print("hello");
    let fake = Fake::new(vec![pane]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let failed = Arc::new(AtomicBool::new(false));
    let options = Options {
        host: HostId([1; 16]),
        config_home: fake.dir.path().to_owned(),
        wanted: Arc::new(|_| true),
        clock: Arc::new(|| Moment(1_000_000)),
        pace: Pace::default(),
    };
    let sink = Arc::clone(&events);
    let sinks = move |_: &str| -> crate::Result<Box<dyn Sink>> {
        let count = Count(Arc::clone(&sink));
        Ok(Box::new(Broken(Arc::clone(&failed), count)))
    };
    let watch = Watch::start(options, Box::new(sinks)).unwrap_or_else(|e| panic!("{e}"));
    let end = Instant::now() + Duration::from_secs(30);
    let mut told = false;
    while watch.health().values().all(|health| health.events < 4) {
        assert!(Instant::now() < end, "nothing was recorded");
        let health = watch.health();
        told |= health.values().any(|health| health.problem.is_some());
        thread::sleep(Duration::from_millis(20));
    }
    assert!(told && watch.is_running());
    assert_eq!(watch.health()["herdr1:default"].restarts, 1);
    watch.stop().unwrap_or_else(|e| panic!("{e}"));
}
