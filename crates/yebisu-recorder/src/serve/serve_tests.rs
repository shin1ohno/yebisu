use super::*;
use crate::store::support::{Bench, Hand, START, ok, record, some, uid};
use std::{
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    thread,
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::Event,
    segment::{Segment, digest},
    sync::{Change, FileInfo, FileName, Frames},
};

/// An iPad on the other end of a connection.
struct Pad {
    stream: UnixStream,
    frames: Frames,
}

impl Pad {
    fn connect(bench: &Bench, idle: Duration) -> (Self, thread::JoinHandle<Result<()>>) {
        let (ours, theirs) = ok(UnixStream::pair());
        let mut server = Server::new(bench.reader());
        let serve = move || serve(&mut server, &mut Pipe::new(&theirs, &theirs, idle));
        let pad = Self {
            stream: ours,
            frames: Frames::default(),
        };
        (pad, thread::spawn(serve))
    }

    fn next(&mut self) -> Option<(Kind, Vec<u8>)> {
        loop {
            if let Some(frame) = ok(self.frames.next_frame()) {
                return Some(frame);
            }
            let mut buffer = [0; 9000];
            match ok(self.stream.read(&mut buffer)) {
                0 => return None,
                count => self.frames.push(&buffer[..count]),
            }
        }
    }

    fn ask(&mut self, ask: &Ask) -> (Kind, Vec<u8>) {
        ok(self.stream.write_all(&ok(sync::ask(ask))));
        some(self.next())
    }

    fn tell(&mut self, ask: &Ask) -> Tell {
        let (kind, payload) = self.ask(ask);
        assert_eq!(kind, Kind::Tell);
        ok(sync::read_tell(&payload))
    }

    fn refusal(&mut self, ask: &Ask) -> Refusal {
        match self.tell(ask) {
            Tell::Refused { why } => why,
            other => panic!("not refused: {other:?}"),
        }
    }
}

fn recorded(bench: &Bench) -> Arc<crate::store::Store> {
    let store = bench.store();
    for terminal in 1..=2 {
        let mut hand = Hand::new(bench, &store, uid(terminal));
        hand.begin();
        hand.print("words\r\n");
        hand.end();
    }
    store
}

const PATIENT: Duration = Duration::from_secs(20);

#[test]
fn an_ipad_gets_every_file() {
    let bench = Bench::new();
    let store = recorded(&bench);
    let (mut pad, server) = Pad::connect(&bench, PATIENT);
    let hello = pad.tell(&Ask::Hello { version: VERSION });
    assert!(matches!(hello, Tell::Hello { host, .. } if host == store.root().host()));
    let Tell::Changes {
        changes,
        next,
        more,
        reset,
        ..
    } = pad.tell(&Ask::List { after: None })
    else {
        panic!("no changes");
    };
    assert_eq!((changes.len(), more, reset), (2, false, false));
    for change in changes {
        let Change::Added(FileInfo {
            name, len, sha256, ..
        }) = change
        else {
            panic!("nothing went");
        };
        let (kind, bytes) = pad.ask(&Ask::Get {
            name,
            offset: 0,
            len: MAX_GET,
        });
        assert_eq!((kind, bytes.len() as u64), (Kind::Data, len));
        assert_eq!(digest(&bytes), sha256);
        ok(Segment::decode(&bytes));
    }
    ok(store.forget(uid(1)));
    let Tell::Changes { changes, .. } = pad.tell(&Ask::List { after: Some(next) }) else {
        panic!("no changes");
    };
    assert_eq!(changes, [Change::Forgotten(uid(1))]);
    drop(pad);
    ok(ok(server.join().map_err(|_| "a panic")));
}

#[test]
fn what_cannot_be_answered_is_refused_and_the_next_request_is_not() {
    let bench = Bench::new();
    let _store = recorded(&bench);
    let (mut pad, _server) = Pad::connect(&bench, PATIENT);
    pad.tell(&Ask::Hello { version: VERSION });
    let get = |terminal, offset, len| Ask::Get {
        name: FileName::Segment {
            uid: uid(terminal),
            index: 0,
        },
        offset,
        len,
    };
    assert_eq!(pad.refusal(&get(9, 0, 1)), Refusal::NotFound);
    assert_eq!(pad.refusal(&get(1, u64::MAX, 1)), Refusal::NotFound);
    assert_eq!(pad.refusal(&get(1, 0, MAX_GET + 1)), Refusal::Limits);
    let report = Ask::Report {
        from: Moment(2),
        to: Moment(1),
    };
    assert_eq!(pad.refusal(&report), Refusal::Limits);
    ok(pad
        .stream
        .write_all(&ok(sync::frame(Kind::Ask, b"{\"dance\":{}}"))));
    let (_, payload) = some(pad.next());
    let malformed = Tell::Refused {
        why: Refusal::Malformed,
    };
    assert_eq!(ok(sync::read_tell(&payload)), malformed);
    assert_eq!(pad.ask(&get(1, 0, 4)).1, b"YRSG");
}

/// The report is made here, of what is recorded right now.
#[test]
fn an_ipad_gets_the_report() {
    let bench = Bench::new();
    let _store = recorded(&bench);
    let (mut pad, _server) = Pad::connect(&bench, PATIENT);
    pad.tell(&Ask::Hello { version: VERSION });
    let ask = Ask::Report {
        from: Moment(0),
        to: Moment(bench.now().0 + 60_000),
    };
    let Tell::Report(report) = pad.tell(&ask) else {
        panic!("no report");
    };
    let report: yebisu_recall::report::Report =
        serde_json::from_value(report).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((report.counts.terminals, report.lanes.len()), (2, 2));
    assert_eq!(report.dropped, 0);
}

/// What a list says of index files has the names of everybody whose text is in them,
/// for a session record has no segment that could tell.
#[test]
fn the_list_names_whose_text_it_is() {
    let bench = Bench::new();
    let store = bench.indexed();
    let mut hand = Hand::new(&bench, &store, uid(1));
    hand.begin();
    let mut record = record("t1");
    record.name = Some(format!("deploy {}\u{7}", "é".repeat(300)));
    record.argv = vec!["/usr/bin/claude".to_owned(), "--resume".to_owned()];
    ok(hand.give(Event::Record(Box::new(record))));
    hand.print("words\r\n");
    let last = bench.now();
    hand.end();
    bench.pass(30_000);
    store.tick();
    assert_eq!(ok(store.feed_text(9)), 1);
    let (mut pad, _server) = Pad::connect(&bench, PATIENT);
    pad.tell(&Ask::Hello { version: VERSION });
    let Tell::Changes { named, next, .. } = pad.tell(&Ask::List { after: None }) else {
        panic!("no list");
    };
    let [called] = &named[..] else {
        panic!("{named:?}");
    };
    assert_eq!((called.uid, called.to), (uid(1), last));
    assert!(called.from >= Moment(START) && called.from <= last);
    assert_eq!(called.cwd, "/home/somebody/project");
    assert_eq!(called.program, "/usr/bin/claude");
    assert!(called.name.starts_with("deploy éé") && called.name.len() <= 200);
    let after = Some(next);
    let Tell::Changes { named, .. } = pad.tell(&Ask::List { after }) else {
        panic!("no list");
    };
    assert!(named.is_empty());
}

#[test]
fn nothing_is_said_before_the_greeting() {
    let bench = Bench::new();
    for (ask, why) in [
        (Ask::List { after: None }, Refusal::Malformed),
        (Ask::Hello { version: 0 }, Refusal::Version),
    ] {
        let (mut pad, _server) = Pad::connect(&bench, PATIENT);
        assert_eq!(pad.refusal(&ask), why);
        assert_eq!(pad.next(), None);
    }
}

#[test]
fn a_frame_that_is_too_long_ends_the_connection() {
    let bench = Bench::new();
    let (mut pad, _server) = Pad::connect(&bench, PATIENT);
    ok(pad.stream.write_all(&[0xff; 64]));
    assert!(pad.next().is_some());
    assert_eq!(pad.next(), None);
}

#[test]
fn a_connection_that_does_nothing_ends() {
    let bench = Bench::new();
    let _store = recorded(&bench);
    let since = Instant::now();
    let (_quiet, server) = Pad::connect(&bench, Duration::from_millis(200));
    ok(ok(server.join().map_err(|_| "a panic")));
    // One that asks and never takes the answers ends as well.
    let (mut pad, server) = Pad::connect(&bench, Duration::from_millis(200));
    let ask = [
        ok(sync::ask(&Ask::Hello { version: VERSION })),
        ok(sync::ask(&Ask::List { after: None })).repeat(2_000),
    ];
    ok(pad.stream.set_write_timeout(Some(Duration::from_secs(2))));
    let _ = pad.stream.write_all(&ask.concat());
    ok(ok(server.join().map_err(|_| "a panic")));
    assert!(since.elapsed() < Duration::from_secs(20));
}

/// A report can take a minute. It is given up when nobody is there to take it, and
/// what is asked meanwhile is answered behind it.
#[test]
fn a_report_ends_with_its_connection() {
    let (ours, theirs) = ok(UnixStream::pair());
    let mut pipe = Pipe::new(&theirs, &theirs, PATIENT);
    let gone = AtomicBool::new(false);
    let work = || {
        ok((&ours).write_all(b"more"));
        thread::sleep(Duration::from_millis(50));
        gone.load(Ordering::Relaxed)
    };
    assert!(!ok(pipe.watch(&gone, work)));
    assert_eq!(ok(pipe.read()).as_deref(), Some(&b"more"[..]));
    let work = || {
        ok(ours.shutdown(Shutdown::Write));
        let since = Instant::now();
        while !gone.load(Ordering::Relaxed) && since.elapsed() < PATIENT {
            thread::sleep(Duration::from_millis(5));
        }
        since.elapsed()
    };
    assert!(ok(pipe.watch(&gone, work)) < PATIENT / 4);
    assert_eq!(ok(pipe.read()), None);

    let bench = Bench::new();
    let _store = recorded(&bench);
    let now = bench.now();
    let mut night = ok(Night::open_until(bench.reader(), now, Arc::new(gone)));
    let given_up = night.report(Moment(0), now);
    assert!(matches!(given_up, Err(Error::Unwanted)), "{given_up:?}");
    let (mut pad, server) = Pad::connect(&bench, PATIENT);
    pad.tell(&Ask::Hello { version: VERSION });
    let (from, to) = (Moment(0), now);
    let ask = ok(sync::ask(&Ask::Report { from, to }));
    ok(pad.stream.write_all(&ask.repeat(200)));
    ok(pad.stream.shutdown(Shutdown::Both));
    ok(ok(server.join().map_err(|_| "a panic")));
}

/// The owner wants a terminal forgotten. "Not found" would tell him that it is.
#[test]
fn a_terminal_that_is_there_is_not_said_to_be_missing() {
    let bench = Bench::new();
    let store = recorded(&bench);
    let forget = |of| Ask::Control {
        action: sync::Action::Forget,
        uid: uid(of),
    };
    let (mut pad, _server) = Pad::connect(&bench, PATIENT);
    pad.tell(&Ask::Hello { version: VERSION });
    // Another recorder has the right to write, and does not answer.
    assert_eq!(pad.refusal(&forget(1)), Refusal::Unavailable);
    assert!(store.root().terminal(uid(1)).exists());
    drop(store);
    let broken = "replay_dys = 3\n";
    ok(std::fs::write(bench.path().join("config.toml"), broken));
    assert_eq!(pad.refusal(&forget(9)), Refusal::NotFound);
    let told = pad.tell(&forget(1));
    assert!(matches!(told, Tell::Controlled { .. }), "{told:?}");
    assert!(!bench.root().terminal(uid(1)).exists());
}

#[test]
fn a_byte_now_and_then_is_no_request() {
    let bench = Bench::new();
    let _store = recorded(&bench);
    let idle = Duration::from_millis(600);
    let (mut pad, server) = Pad::connect(&bench, idle);
    let since = Instant::now();
    // Whole requests keep it open.
    for _ in 0..5 {
        pad.tell(&Ask::Hello { version: VERSION });
        thread::sleep(idle / 3);
    }
    assert!(since.elapsed() > idle && !server.is_finished());
    ok(pad.stream.write_all(&1000_u32.to_le_bytes()));
    let since = Instant::now();
    while !server.is_finished() && since.elapsed() < 20 * idle {
        let _ = pad.stream.write_all(b" ");
        thread::sleep(idle / 6);
    }
    assert!(since.elapsed() < 10 * idle, "{:?}", since.elapsed());
    ok(ok(server.join().map_err(|_| "a panic")));
}
