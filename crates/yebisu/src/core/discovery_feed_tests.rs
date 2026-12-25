//! Issue 2103: one connection reads all of a host's lists.
use super::*;
use std::{cell::Cell, collections::VecDeque, process::Stdio, rc::Rc};

/// Time that passes only when a stream waits or a worker sleeps.
#[derive(Clone)]
struct TestClock {
    start: Instant,
    passed: Rc<Cell<Duration>>,
}

impl TestClock {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            passed: Rc::default(),
        }
    }

    fn pass(&self, time: Duration) {
        self.passed.set(self.passed.get() + time);
    }
}

impl Clock for TestClock {
    fn now(&self) -> Instant {
        self.start + self.passed.get()
    }

    fn sleep(&self, time: Duration) {
        self.pass(time);
    }
}

/// A stream that gives each piece after its wait, then ends.
struct Host {
    clock: TestClock,
    pieces: VecDeque<(Duration, Vec<u8>)>,
    asked: Rc<Cell<usize>>,
}

impl Read for Host {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        const STEP: Duration = Duration::from_millis(100);
        let Some((wait, piece)) = self.pieces.front_mut() else {
            return Ok(0);
        };
        if *wait >= STEP {
            *wait -= STEP;
            self.clock.pass(STEP);
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let count = piece.len().min(bytes.len());
        bytes[..count].copy_from_slice(&piece[..count]);
        self.pieces.pop_front();
        Ok(count)
    }
}

impl Write for Host {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.asked.set(self.asked.get() + 1);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const PERIOD: Duration = Duration::from_secs(5);
const LIST: &[u8] = b"\n\"begin\"\n[\"default\",null]\n\"end\"\n\"next\"\n";

/// Runs a worker whose connections give `streams` in turn; the feed ends with
/// the last of them. Returns each answer with its time, and the connections.
fn answers(streams: Vec<Vec<(Duration, Vec<u8>)>>) -> (Vec<(Duration, bool)>, usize) {
    let clock = TestClock::new();
    let feed = Arc::new(Feed::default());
    let weak = Arc::downgrade(&feed);
    let connections = Cell::new(0);
    let mut streams = VecDeque::from(streams);
    let mut keeps = Some(feed);
    let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
    /// Looks at the feed whenever the worker reads.
    struct Watched(
        Host,
        Weak<Feed>,
        Rc<std::cell::RefCell<Vec<(Duration, bool)>>>,
        Rc<Cell<u64>>,
    );
    impl Watched {
        fn look(&self) {
            if let Some(feed) = self.1.upgrade() {
                let state = feed.state();
                if state.count > self.3.get() {
                    self.3.set(state.count);
                    let at = self.0.clock.passed.get();
                    self.2.borrow_mut().push((at, state.latest.is_some()));
                }
            }
        }
    }
    impl Read for Watched {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            self.look();
            self.0.read(bytes)
        }
    }
    impl Write for Watched {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let count = Rc::new(Cell::new(0));
    run(
        &weak,
        &clock,
        || (),
        || {
            let Some(pieces) = streams.pop_front() else {
                // The last session leaves.
                keeps = None;
                return None;
            };
            connections.set(connections.get() + 1);
            let host = Host {
                clock: clock.clone(),
                pieces: pieces.into(),
                asked: Rc::default(),
            };
            Some(Watched(host, weak.clone(), seen.clone(), count.clone()))
        },
    );
    let seen = seen.borrow().clone();
    (seen, connections.get())
}

#[test]
fn issue_2103_a_minute_of_lists_takes_one_connection() {
    let minute = || vec![(PERIOD, LIST.to_vec()); 12];
    let (seen, connections) = answers(vec![minute()]);
    assert_eq!(connections, 1);
    assert_eq!(seen.len(), 12, "{seen:?}");
    assert!(seen.iter().all(|(_, list)| *list));
    // The stream drops once: one more connection, and one failed answer.
    let (seen, connections) = answers(vec![minute(), minute()]);
    assert_eq!(connections, 2);
    let failed: Vec<_> = seen.iter().filter(|(_, list)| !list).collect();
    assert_eq!((seen.len(), failed.len()), (25, 1), "{seen:?}");
    // The failure is looked at when the next connection reads.
    let pause = seen[12].0 - seen[11].0;
    assert!(pause >= PERIOD, "no pause before it: {pause:?}");
}

#[test]
fn issue_2103_a_stream_that_stalls_or_prints_no_list_is_left() {
    // Nothing comes for 60 s, though the connection stays.
    let stalled = vec![
        (PERIOD, LIST.to_vec()),
        (Duration::from_secs(60), LIST.to_vec()),
    ];
    let (seen, connections) = answers(vec![stalled, vec![(PERIOD, LIST.to_vec())]]);
    assert_eq!(connections, 2);
    let (at, list) = seen[1];
    assert!(!list && at <= PERIOD + LATER + RETRY, "{seen:?}");
    // Output without an end is not kept.
    let endless = vec![(Duration::ZERO, vec![b'x'; 8192]); 1000];
    let (seen, connections) = answers(vec![endless, vec![(PERIOD, LIST.to_vec())]]);
    assert_eq!(connections, 2);
    assert!(!seen[0].1, "{seen:?}");
}

/// The sessions of one host share its connection, and one that joins later
/// waits for a list made after it did.
#[test]
fn issue_2103_the_sessions_of_a_host_share_one_connection() -> io::Result<()> {
    let feeds = Feeds::new();
    let mut workers = Vec::new();
    let mut first = feeds.join("host", |feed| {
        workers.push(feed);
        Ok(())
    })?;
    let feed = workers[0].upgrade().ok_or(io::ErrorKind::NotFound)?;
    let clock = TestClock::new();
    feed.publish(Some(b"old".to_vec()), clock.now());
    let mut second = feeds.join("host", |_| panic!("a second connection to the host"))?;
    let wait = Duration::from_millis(1);
    assert!(first.next(wait).is_some_and(|answer| answer.is_some()));
    assert!(second.next(wait).is_none(), "an old list was taken as new");
    let asked = Rc::new(Cell::new(0));
    clock.pass(PERIOD);
    follow(
        &workers[0],
        &clock,
        || true,
        Host {
            clock: clock.clone(),
            pieces: [(Duration::ZERO, LIST.to_vec())].into(),
            asked: asked.clone(),
        },
    );
    assert_eq!(
        asked.get(),
        1,
        "the second session's list was not asked for"
    );
    for reader in [&mut first, &mut second] {
        let list = reader.next(wait).flatten().unwrap_or_default();
        assert!(list.ends_with(b"\"end\""), "{list:?}");
    }
    // One that leaves takes nothing from the others.
    drop(first);
    clock.pass(PERIOD);
    feed.publish(Some(b"later".to_vec()), clock.now());
    assert!(second.next(wait).flatten().is_some());
    // The feed ends with its last session; the next one starts another.
    drop((second, feed));
    let mut started = false;
    let _third = feeds.join("host", |_| {
        started = true;
        Ok(())
    })?;
    assert!(started && workers[0].upgrade().is_none());
    Ok(())
}

/// A space loses its saved layout when two lists in a row do not have it. A list
/// that another session asked for in between, a moment after the last, is not
/// the second: a server that restarts would lose its layout.
#[test]
fn issue_2103_a_session_that_joins_hurries_no_other() -> io::Result<()> {
    let feeds = Feeds::new();
    let mut first = feeds.join("host", |_| Ok(()))?;
    let feed = first.feed.clone();
    let clock = TestClock::new();
    let wait = Duration::from_millis(1);
    let list = || Some(b"list".to_vec());
    feed.publish(list(), clock.now());
    assert!(first.next(wait).is_some());
    let mut second = feeds.join("host", |_| panic!("a second connection to the host"))?;
    clock.pass(Duration::from_millis(300));
    feed.publish(list(), clock.now());
    assert!(second.next(wait).is_some(), "the new session waits");
    assert!(first.next(wait).is_none(), "two lists 0.3 s apart");
    clock.pass(PERIOD);
    feed.publish(list(), clock.now());
    assert!(first.next(wait).is_some() && second.next(wait).is_some());
    // A failure is told at once, and so is the list after it.
    feed.publish(None, clock.now());
    assert!(first.next(wait).is_some_and(|answer| answer.is_none()));
    feed.publish(list(), clock.now());
    assert!(first.next(wait).flatten().is_some());
    Ok(())
}

/// A host whose trust was taken back, or changed, is not read on over the
/// connection that the old trust allowed.
#[test]
fn issue_2103_a_change_of_trust_ends_the_connection() {
    let clock = TestClock::new();
    let feed = Arc::new(Feed::default());
    let weak = Arc::downgrade(&feed);
    let mut keeps = Some(feed.clone());
    drop(feed);
    let opened = Cell::new(0);
    let changed = PERIOD * 3;
    run(
        &weak,
        &clock,
        || clock.passed.get() > changed,
        || {
            opened.set(opened.get() + 1);
            if opened.get() > 1 {
                // The host is refused now; its last session leaves.
                let at = clock.passed.get();
                assert!(at <= changed + RETRY + Duration::from_secs(1), "{at:?}");
                let feed = keeps.take().unwrap_or_default();
                assert_eq!(feed.state().count, 4, "3 lists and the end");
                assert!(feed.state().latest.is_none(), "an old list stayed");
                return None;
            }
            Some(Host {
                clock: clock.clone(),
                pieces: vec![(PERIOD, LIST.to_vec()); 12].into(),
                asked: Rc::default(),
            })
        },
    );
    assert_eq!(opened.get(), 2);
}

/// The program on the host: a list at once, one when asked, and its end with
/// the connection's. Then the same with only names, which comes by itself.
#[test]
fn issue_2103_the_hosts_program_prints_lists_until_the_connection_ends() -> crate::Result<()> {
    let home = std::env::temp_dir().join(format!("yf{:x}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".local/state/herdr-core/one"))?;
    let whole = super::super::discovery::script(true);
    let names = whole
        .replace("command -v python3", "false")
        .replace("sleep 5", "sleep 0.1");
    for (script, asks, list) in [
        (
            whole,
            true,
            &b"\n\"begin\"\n[\"one\", null]\n\"end\"\n\"next\"\n"[..],
        ),
        (names, false, b"\0one\0\0\n\"next\"\n"),
    ] {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .env_clear()
            .env("HOME", &home)
            .env("SHELL", "/bin/sh")
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child
            .stdin
            .take()
            .ok_or(io::Error::from(io::ErrorKind::NotFound))?;
        let mut output = child
            .stdout
            .take()
            .ok_or(io::Error::from(io::ErrorKind::NotFound))?;
        // Timed from the first list: a Mac's python3 looks for itself in Xcode
        // when it first runs, which takes up to 5 s.
        let mut first = None;
        for more in [true, true, false] {
            let mut read = vec![0; list.len()];
            output.read_exact(&mut read)?;
            first.get_or_insert_with(Instant::now);
            assert_eq!(
                String::from_utf8_lossy(&read),
                String::from_utf8_lossy(list)
            );
            if asks && more {
                input.write_all(b"\n")?;
            }
        }
        let start = first.unwrap_or_else(Instant::now);
        assert!(start.elapsed() < Duration::from_secs(4), "it was not asked");
        // With python3 the end of our side is enough; else the next list finds
        // that nothing reads it.
        drop(input);
        if asks {
            assert!(child.wait()?.success());
        }
        drop(output);
        child.wait()?;
        assert!(start.elapsed() < Duration::from_secs(4), "it outlived us");
    }
    std::fs::remove_dir_all(&home)?;
    Ok(())
}
