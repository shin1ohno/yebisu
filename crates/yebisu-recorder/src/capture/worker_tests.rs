//! The worker against a core that says exactly what a test wants.

use super::*;
use crate::{
    Result,
    capture::{Known, Options},
    core::{
        discover::Session,
        link::{Link, Reading},
        paint::PREFIX,
        wire::{End, Hello, Identity, ReadText, ServerStatus, Snapshot},
    },
};
use std::{
    io::Read,
    os::unix::net::UnixStream,
    path::Path,
    sync::{Mutex, PoisonError},
};
use yebisu_recall::{
    event_code::Cursor,
    model::{Gap, GapCause, HostId, PaintReason},
};

#[derive(Clone, Default)]
struct Shelf {
    full: Arc<Mutex<bool>>,
    events: Arc<Mutex<Vec<(Moment, Event)>>>,
    known: Option<Known>,
    ended: Arc<Mutex<u32>>,
    heard: Arc<Mutex<Vec<u64>>>,
}

impl Sink for Shelf {
    fn known(&mut self, _: TerminalUid) -> Result<Option<Known>> {
        Ok(self.known.clone())
    }
    fn append(&mut self, _: TerminalUid, at: Moment, event: Event) -> Result<()> {
        if *self.full.lock().unwrap_or_else(PoisonError::into_inner) {
            return Err(crate::Error::Disconnected);
        }
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        events.push((at, event));
        Ok(())
    }
    fn heard(&mut self, _: TerminalUid, until: Moment) {
        let mut heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        heard.push(until.0);
    }
    fn ended(&mut self, _: TerminalUid) -> Result<()> {
        *self.ended.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Ok(())
    }
}

struct Play {
    worker: Worker,
    shelf: Shelf,
    /// The core's end of the connection.
    wire: UnixStream,
    state: tempfile::TempDir,
    channel: u32,
}

fn ok<T, E: std::fmt::Display>(result: std::result::Result<T, E>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

fn core(state: &Path, id: &str, pid: u32) -> (Arc<Core>, UnixStream) {
    let (ours, theirs) = ok(UnixStream::pair());
    ok(theirs.set_nonblocking(true));
    let hello = Hello {
        generation: 1,
        version: "0.1.13".to_owned(),
        core: Identity { id: id.to_owned() },
        framed: true,
        features: Vec::new(),
    };
    let session = Session {
        name: "test".to_owned(),
        state: state.to_owned(),
        socket: state.join("none"),
    };
    let status = ServerStatus { pid, uptime_ms: 0 };
    let link = ok(Link::new(pid, ours));
    let core = Core::new(
        hello,
        session,
        link,
        state.join("config.toml"),
        status,
        Moment(0),
    );
    (Arc::new(core), theirs)
}

fn terminal(address: &str) -> Terminal {
    Terminal {
        address: address.to_owned(),
        argv: vec!["sh".to_owned()],
        state: "live".to_owned(),
        pid: Some(9),
        created_ms: 995,
        cols: 200,
        rows: 120,
        ..Terminal::default()
    }
}

fn lines(range: std::ops::Range<u32>) -> String {
    range.map(|n| format!("this is line {n:05}\r\n")).collect()
}

/// As the core draws: history, then the screen.
fn paint(history: &str, screen: &str) -> Vec<u8> {
    let mut paint = PREFIX.to_vec();
    if !history.is_empty() {
        paint.extend(history.trim_end().as_bytes());
        paint.extend(b"\x1b[0m\r\n");
        paint.extend([b'\n'; 120]);
        paint.extend(b"\x1b[H\x1b[2J");
    }
    paint.extend(screen.as_bytes());
    paint.extend(b"\x1b[?9001l");
    paint
}

impl Play {
    fn new(known: Option<Known>) -> Self {
        Self::with(known, |_| {})
    }

    /// One whose terminals nobody has written to, by the kernel's word.
    fn untouched(known: Option<Known>) -> Self {
        Self::with(known, |shared| shared.still = |_, _, _| true)
    }

    fn with(known: Option<Known>, change: impl FnOnce(&mut Shared)) -> Self {
        let shelf = Shelf {
            known,
            ..Shelf::default()
        };
        let state = ok(tempfile::tempdir());
        let mut options = Options::new(HostId([3; 16]));
        options.compare_every = Duration::ZERO;
        options.clock = Arc::new(|| Moment(5000));
        let mut shared = Shared::new(&options);
        shared.booted = None;
        // Not what the process 9 of this host happens to be.
        (shared.still, shared.made) = (|_, _, _| false, |_| None);
        shared.silent = |_| false;
        // The clock stands at a later time than the items have.
        shared.late = u64::MAX;
        change(&mut shared);
        let shared = Arc::new(shared);
        let queue = Arc::new(Queue::new(1 << 20));
        let mut worker = Worker::new(shared, queue, Box::new(shelf.clone()));
        let (core, wire) = core(state.path(), "core", 1);
        worker.work(Item::Up {
            at: Moment(1000),
            core,
            terminals: Vec::new(),
        });
        Self {
            worker,
            shelf,
            wire,
            state,
            channel: 0,
        }
    }

    fn notice(&mut self, at: u64, address: &str, change: Change) {
        self.worker.work(Item::Notice {
            at: Moment(at),
            notice: Box::new(Notice::Changed {
                address: address.to_owned(),
                change,
            }),
        });
    }

    /// The core's answer to an attach, and the first paint.
    fn attach(&mut self, at: u64, opening: Opening, paint: &[u8]) {
        self.channel += 1;
        let result = Ok(Box::new(Attached {
            channel: self.channel,
            terminal: terminal("t1"),
            size_control: false,
        }));
        self.worker.work(Item::Attached {
            at: Moment(at),
            asked: Moment(at),
            address: "t1".to_owned(),
            opening,
            result,
        });
        self.data(at, self.channel, paint);
    }

    /// Output, and the proof that there was no more of it by then.
    fn data(&mut self, at: u64, number: u32, bytes: &[u8]) {
        self.more(at, number, bytes);
        self.prove(at, number);
        self.prove(at, number);
    }

    /// Output of which nobody knows whether it was all.
    fn more(&mut self, at: u64, number: u32, bytes: &[u8]) {
        self.bring(at, number, bytes, bytes.len());
    }

    /// Output, and how much of it stands where it belongs for certain.
    fn bring(&mut self, at: u64, number: u32, bytes: &[u8], sure: usize) {
        self.worker.work(Item::Data {
            at: Moment(at),
            channel: self.on(number),
            bytes: bytes.to_vec(),
            sure,
        });
    }

    /// Everything on the stream up to a moment was read.
    fn prove(&mut self, at: u64, number: u32) {
        self.worker.work(Item::Heard {
            at: Moment(at),
            streams: vec![(self.on(number), Moment(at))],
        });
    }

    fn on(&self, number: u32) -> Channel {
        Channel {
            generation: self.worker.generation,
            number,
        }
    }

    fn close(&mut self, at: u64, end: End) {
        self.worker.work(Item::Closed {
            at: Moment(at),
            channel: Channel {
                generation: self.worker.generation,
                number: self.channel,
            },
            end: Some(end),
        });
    }

    fn read(&mut self, at: u64, reading: Reading, text: &str) {
        self.worker.work(Item::Read {
            at: Moment(at),
            address: "t1".to_owned(),
            reading,
            result: Ok(ReadText {
                text: text.to_owned(),
                complete: true,
            }),
        });
    }

    /// A terminal made in front of the recorder, with a blank screen.
    fn begin(&mut self) {
        self.notice(1000, "t1", Change::Created(Box::new(terminal("t1"))));
        self.attach(1001, Opening::First, &paint("", ""));
        self.events();
    }

    fn events(&mut self) -> Vec<Event> {
        let mut events = self
            .shelf
            .events
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        events.drain(..).map(|(_, event)| event).collect()
    }

    /// What the worker asked the core since the last time, as text.
    fn asked(&mut self) -> String {
        let mut bytes = vec![0; 1 << 16];
        let read = self.wire.read(&mut bytes).unwrap_or(0);
        String::from_utf8_lossy(&bytes[..read]).into_owned()
    }

    fn quiet(&mut self) {
        thread::sleep(Duration::from_millis(20));
        self.worker.tick();
    }

    /// Makes this the size of a terminal nobody types in.
    fn headless(&self, size: &str) {
        let config = format!("headless = \"{size}\"");
        ok(std::fs::write(
            self.state.path().join("config.toml"),
            config,
        ));
    }

    fn count(&self, printed: u64) {
        let text = format!(
            r#"{{"terminals":{{"1":{{"address":"t1","created_ms":995,"state":"finished","pid":null,"printed":{printed}}}}}}}"#
        );
        ok(std::fs::write(
            self.state.path().join("terminals.json"),
            text,
        ));
    }
}

fn exit() -> End {
    End {
        exit_code: Some(0),
        signal: None,
        reason: "exited".to_owned(),
        finished_ms: Some(1500),
    }
}

fn ended() -> Event {
    Event::Ended {
        code: Some(0),
        signal: None,
        reason: "exited".to_owned(),
    }
}

fn gap(cause: GapCause, from: u64, to: u64, lines: Option<u64>) -> Event {
    Event::Gap(Gap {
        cause,
        from: Moment(from),
        to: Moment(to),
        lines,
    })
}

#[test]
fn a_whole_life_has_no_gap() {
    let mut play = Play::new(None);
    play.notice(1000, "t1", Change::Created(Box::new(terminal("t1"))));
    play.attach(1001, Opening::First, &paint("", ""));
    play.data(1100, 1, lines(0..3).as_bytes());
    play.count(3);
    play.notice(1500, "t1", Change::Finished(exit()));
    play.close(1500, exit());
    assert!(play.asked().contains(r#""lines":0"#));
    play.read(1501, Reading::Last, lines(0..3).trim_end());
    let events = play.events();
    assert!(matches!(events[0], Event::Record(_)));
    assert_eq!(
        events[1],
        Event::Size {
            cols: 200,
            rows: 120
        }
    );
    assert!(matches!(
        events[2],
        Event::Paint {
            reason: PaintReason::Attached,
            ..
        }
    ));
    assert_eq!(events[3], Event::Output(lines(0..3).into_bytes()));
    assert_eq!(
        events[4],
        Event::Compared {
            rows: 120,
            differed: 0
        }
    );
    assert_eq!(events[5..], [ended()]);
    assert_eq!(
        *play
            .shelf
            .ended
            .lock()
            .unwrap_or_else(PoisonError::into_inner),
        1
    );
}

#[test]
fn the_cores_own_count_accuses_a_recording_that_misses_lines() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..3).as_bytes());
    play.count(5);
    play.close(1500, exit());
    // The last screen agrees: only the count knows.
    play.read(1501, Reading::Last, lines(0..3).trim_end());
    let events = play.events();
    let missing = gap(GapCause::Unexplained, 995, 1500, Some(2));
    assert_eq!(events[events.len() - 2..], [missing, ended()]);
}

#[test]
fn a_last_screen_that_differs_is_a_gap_and_a_new_drawing() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..3).as_bytes());
    play.close(1500, exit());
    play.read(1501, Reading::Last, "this is line 00000\nsomething else");
    let events = play.events();
    assert_eq!(
        events[1],
        Event::Compared {
            rows: 120,
            differed: 3
        }
    );
    assert_eq!(events[2], gap(GapCause::Unexplained, 995, 1500, None));
    assert!(matches!(&events[3], Event::Paint { bytes, .. } if bytes.ends_with(b"something else")));
}

#[test]
fn a_paint_in_the_middle_is_accounted_for_with_history() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.asked();
    play.data(1200, 1, &paint("", "whatever the core drew"));
    assert!(play.asked().contains("terminal.attach"));
    // Nothing of the old stream counts any more.
    play.data(1201, 1, b"later");
    play.attach(
        1202,
        Opening::Again,
        &paint(&lines(0..230), &lines(230..300)),
    );
    let events = play.events();
    // Every line came back, but not what may have been drawn and wiped.
    assert_eq!(events[1], gap(GapCause::FellBehind, 1100, 1202, None));
    let Event::Paint { reason, bytes } = &events[3] else {
        panic!("{:?}", events[3])
    };
    assert_eq!(*reason, PaintReason::FellBehind);
    let text = String::from_utf8_lossy(bytes);
    assert!(
        !text.contains("line 00199") && text.contains("line 00200"),
        "no line twice"
    );
    assert_eq!(events.len(), 4);
}

#[test]
fn a_paint_that_joins_nothing_is_a_gap() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..200).as_bytes());
    play.data(1200, 1, &paint("", "whatever"));
    play.attach(1202, Opening::Again, &paint(&lines(900..1200), "end"));
    let events = play.events();
    assert_eq!(events[1], gap(GapCause::FellBehind, 1100, 1202, None));
    assert!(matches!(
        events[3],
        Event::Paint {
            reason: PaintReason::FellBehind,
            ..
        }
    ));
}

#[test]
fn a_full_screen_program_leaves_no_proof() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, format!("\x1b[?1049h{}", lines(0..50)).as_bytes());
    play.worker.work(Item::Down { at: Moment(1300) });
    let (core, wire) = core(play.state.path(), "core", 2);
    play.wire = wire;
    play.worker.work(Item::Up {
        at: Moment(1400),
        core,
        terminals: vec![terminal("t1")],
    });
    let screen = format!("\x1b[?1049h{}", lines(0..50));
    play.attach(1401, Opening::First, &paint("", &screen));
    let events = play.events();
    assert_eq!(events[1], gap(GapCause::CoreRestarted, 1100, 1401, None));
}

#[test]
fn a_recorder_that_comes_back_joins_its_masked_recording() {
    let mut tail: Vec<_> = lines(0..200).lines().map(str::to_owned).collect();
    tail[190] = "this is **** *****".to_owned();
    let mut play = Play::untouched(Some(Known {
        at: Moment(900),
        tail,
        cols: 200,
        rows: 120,
        ..Known::default()
    }));
    play.worker.work(Item::Notice {
        at: Moment(1000),
        notice: Box::new(Notice::Missed(Snapshot {
            channel: None,
            terminals: vec![terminal("t1")],
        })),
    });
    assert!(play.asked().contains("terminal.attach"));
    play.attach(
        1001,
        Opening::Again,
        &paint(&lines(50..190), &lines(190..200)),
    );
    let events = play.events();
    let records = events
        .iter()
        .filter(|event| matches!(event, Event::Record(_)));
    assert_eq!(records.count(), 1);
    // Nobody can say what title it had before, so it is said again.
    assert!(events.contains(&Event::Title(String::new())));
    // The gap goes first: a recorder that dies here must not leave an event
    // behind which seems to say that it was there.
    let [found, _, Event::Paint { bytes, .. }, ..] = &events[..] else {
        panic!("{} events", events.len())
    };
    assert_eq!(*found, gap(GapCause::RecorderDown, 900, 1001, Some(0)));
    let text = String::from_utf8_lossy(bytes);
    assert!(!text.contains("line 00189") && text.contains("line 00190"));
}

/// Its last moment is days ahead of the clock, which was set right since. It gets the
/// time that the others have; the sink knows how to go on with it.
#[test]
fn a_recording_days_ahead_does_not_stop_the_time() {
    let far = 5_000 + 72 * 60 * 60 * 1_000;
    let mut play = Play::new(Some(Known {
        last: Cursor {
            at: Moment(far),
            seq: 9,
        },
        at: Moment(far - 500),
        tail: lines(0..10).lines().map(str::to_owned).collect(),
        cols: 200,
        rows: 120,
        ended: false,
    }));
    play.worker.work(Item::Notice {
        at: Moment(5_000),
        notice: Box::new(Notice::Missed(Snapshot {
            channel: None,
            terminals: vec![terminal("t1")],
        })),
    });
    play.attach(5_001, Opening::Again, &paint("", &lines(0..12)));
    for at in [6_000, 7_000, 8_000] {
        play.data(at, 1, b"more\r\n");
    }
    let kept = play.shelf.events.lock();
    let kept = kept.unwrap_or_else(PoisonError::into_inner).clone();
    let printed = kept.iter().rev().take(3).map(|(at, _)| at.0);
    assert_eq!(printed.collect::<Vec<_>>(), [8_000, 7_000, 6_000]);
    for (at, event) in &kept {
        assert!(at.0 < far, "{at:?} {event:?}");
        if let Event::Gap(gap) = event {
            assert!(gap.from <= gap.to && gap.to.0 < far, "{gap:?}");
            assert_eq!(gap.lines, None);
        }
    }
    let heard = play.shelf.heard.lock();
    let heard = heard.unwrap_or_else(PoisonError::into_inner);
    assert!(heard.iter().all(|until| *until < far), "{heard:?}");
}

#[test]
fn a_terminal_known_to_be_complete_is_left_alone() {
    let mut play = Play::new(Some(Known {
        ended: true,
        ..Known::default()
    }));
    let mut listed = terminal("t1");
    listed.state = "finished".to_owned();
    play.asked();
    play.worker.list(Moment(1000), &[listed], false);
    assert_eq!((play.asked().as_str(), play.events().len()), ("", 0));
}

#[test]
fn a_clock_that_steps_back_is_noted_in_every_terminal() {
    let mut play = Play::new(None);
    play.begin();
    play.worker.work(Item::Clock {
        at: Moment(1200),
        wall: Moment(700),
    });
    assert_eq!(play.events(), [Event::Clock(Moment(700))]);
}

#[test]
fn a_terminal_that_is_gone_after_an_interruption_ends_with_a_gap() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, b"some");
    play.worker.work(Item::Down { at: Moment(1300) });
    let (core, _wire) = core(play.state.path(), "another core", 2);
    play.worker.work(Item::Up {
        at: Moment(1400),
        core,
        terminals: vec![terminal("t1")],
    });
    // The other core's one is recorded once it was drawn.
    play.attach(1401, Opening::First, &paint("", "of another"));
    let events = play.events();
    assert_eq!(events[1], gap(GapCause::LinkLost, 1100, 1400, None));
    assert!(matches!(&events[3], Event::Ended { reason, .. } if reason == "removed"));
    // The same address on the other core is another terminal.
    assert!(matches!(&events[4], Event::Record(record) if record.core == "another core"));
}

/// Lets the worker compare, and answers with `screen`, then `after` on both.
fn compared(play: &mut Play, screen: &str, after: &str) -> Vec<Event> {
    play.asked();
    play.quiet();
    assert!(play.asked().contains("terminal.attach"));
    play.attach(1300, Opening::Check, &paint("", screen));
    play.data(1301, 1, after.as_bytes());
    play.data(1301, play.channel, after.as_bytes());
    play.quiet();
    // A difference counts only when it stays.
    thread::sleep(Duration::from_millis(500));
    play.quiet();
    play.events()
}

#[test]
fn a_screen_is_compared_with_the_cores_drawing_of_it() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..10).as_bytes());
    let events = compared(&mut play, &lines(0..10), "and on");
    let [
        Event::Output(_),
        Event::Output(_),
        Event::Compared { rows, differed: 0 },
    ] = events[..]
    else {
        panic!("{events:?}")
    };
    assert!(rows >= 120);
}

#[test]
fn a_screen_that_differs_is_an_unexplained_gap() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, lines(0..10).as_bytes());
    let events = compared(&mut play, &lines(1..11), "");
    assert!(
        matches!(events[1], Event::Compared { differed: 10, .. }),
        "another count"
    );
    assert_eq!(events[2], gap(GapCause::Unexplained, 995, 5000, None));
    assert!(matches!(
        events[3],
        Event::Paint {
            reason: PaintReason::AttachedAgain,
            ..
        }
    ));
}

/// Resizes a terminal that shows ten lines, and lets the worker compare it with
/// `theirs`. Returns what it says of a difference that stays.
fn resized(play: &mut Play, mode: &str, theirs: &str) -> Vec<Event> {
    play.begin();
    play.data(1100, 1, [mode, &lines(0..10)].concat().as_bytes());
    play.notice(
        1150,
        "t1",
        Change::Size {
            cols: 100,
            rows: 30,
        },
    );
    play.headless("100x30");
    play.asked();
    play.quiet();
    assert!(play.asked().contains("terminal.attach"));
    play.channel += 1;
    let result = Ok(Box::new(Attached {
        channel: play.channel,
        terminal: Terminal {
            cols: 100,
            rows: 30,
            ..terminal("t1")
        },
        size_control: false,
    }));
    play.worker.work(Item::Attached {
        at: Moment(1300),
        asked: Moment(1300),
        address: "t1".to_owned(),
        opening: Opening::Check,
        result,
    });
    play.data(1300, play.channel, &paint("", theirs));
    play.quiet();
    let size = Event::Size {
        cols: 100,
        rows: 30,
    };
    assert_eq!(
        play.events()[1..],
        [size],
        "a difference is not said at once"
    );
    thread::sleep(Duration::from_millis(500));
    play.quiet();
    play.events()
}

#[test]
fn a_resized_screen_with_the_same_text_is_only_drawn_again() {
    let mut play = Play::new(None);
    let events = resized(&mut play, "", &lines(4..10));
    // Both show the same text, cut into rows in another way.
    let [
        Event::Compared { differed: 0, .. },
        Event::Paint { reason, .. },
    ] = &events[..]
    else {
        panic!("{} events", events.len())
    };
    assert_eq!(*reason, PaintReason::Redrawn);
}

#[test]
fn what_a_full_disk_refused_is_declared_and_said_again() {
    let mut play = Play::new(None);
    play.begin();
    play.notice(1050, "t1", Change::Title("before".to_owned()));
    play.data(1100, 1, lines(0..200).as_bytes());
    play.events();
    let full = play.shelf.full.clone();
    let fill = |yes| *full.lock().unwrap_or_else(PoisonError::into_inner) = yes;
    fill(true);
    play.data(1200, 1, lines(200..210).as_bytes());
    play.notice(1210, "t1", Change::Title("meanwhile".to_owned()));
    play.notice(
        1220,
        "t1",
        Change::Size {
            cols: 100,
            rows: 30,
        },
    );
    fill(false);
    // Nothing goes to the sink before it had time to recover.
    play.data(1230, 1, b"later");
    assert_eq!(play.events(), []);
    play.headless("100x30");
    play.asked();
    for terminal in play.worker.terminals.values_mut() {
        terminal.recover();
    }
    play.quiet();
    assert!(play.asked().contains("terminal.attach"));
    play.channel += 1;
    let mut listed = terminal("t1");
    (listed.cols, listed.rows, listed.title) = (100, 30, "meanwhile".to_owned());
    play.worker.work(Item::Attached {
        at: Moment(1300),
        asked: Moment(1300),
        address: "t1".to_owned(),
        opening: Opening::Again,
        result: Ok(Box::new(Attached {
            channel: play.channel,
            terminal: listed,
            size_control: false,
        })),
    });
    play.data(
        1300,
        play.channel,
        &paint(&lines(100..190), &lines(190..215)),
    );
    let events = play.events();
    let said = |wanted: &Event| events.contains(wanted);
    assert!(said(&Event::Title("meanwhile".to_owned())));
    assert!(said(&Event::Size {
        cols: 100,
        rows: 30
    }));
    assert_eq!(events[0], gap(GapCause::StorageFull, 1100, 1300, None));
    assert!(matches!(events[2], Event::Paint { .. }));
}

#[test]
fn an_interruption_that_is_open_at_the_end_is_declared() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, b"some");
    play.worker.work(Item::Down { at: Moment(1300) });
    let Play { worker, shelf, .. } = play;
    worker.queue.close();
    worker.run();
    let events = shelf.events.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, last) = &events[events.len() - 1];
    assert_eq!(*last, gap(GapCause::LinkLost, 1100, 5000, None));
}

#[test]
fn a_terminal_that_nobody_saw_is_declared() {
    let mut play = Play::new(None);
    play.notice(1000, "t1", Change::Created(Box::new(terminal("t1"))));
    let refused = |kind: &str| Refusal(kind.to_owned());
    play.worker.work(Item::Attached {
        at: Moment(1001),
        asked: Moment(1001),
        address: "t1".to_owned(),
        opening: Opening::First,
        result: Err(refused("not_found")),
    });
    play.notice(1002, "t1", Change::Finished(exit()));
    play.notice(1002, "t1", Change::Removed);
    let events = play.events();
    let nothing = Event::Compared {
        rows: 0,
        differed: 0,
    };
    let unseen = gap(GapCause::BeforeRecording, 995, 1002, None);
    let size = Event::Size {
        cols: 200,
        rows: 120,
    };
    assert!(matches!(events[0], Event::Record(_)));
    assert_eq!(events[1..], [unseen, size, nothing, ended()]);
    assert!(play.worker.terminals.is_empty());
}

#[test]
fn a_kept_terminal_that_got_a_new_program_unseen_goes_on() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, b"first life");
    let lost = End {
        signal: Some(9),
        reason: "signaled".to_owned(),
        ..End::default()
    };
    play.notice(1200, "t1", Change::Lost(lost));
    play.worker.work(Item::Down { at: Moment(1300) });
    play.events();
    let (core, wire) = core(play.state.path(), "core", 2);
    play.wire = wire;
    play.worker.work(Item::Up {
        at: Moment(1400),
        core,
        terminals: vec![terminal("t1")],
    });
    play.attach(1401, Opening::First, &paint("", "second life"));
    let events = play.events();
    // What the first program still printed is unknown, then it ended, and what
    // the second one printed before the connection came back is unknown too.
    let [
        Event::Gap(first),
        Event::Ended { .. },
        Event::Gap(second),
        Event::Paint { .. },
    ] = &events[..]
    else {
        panic!("{} events", events.len())
    };
    assert_eq!((first.cause, first.lines), (GapCause::CoreRestarted, None));
    assert_eq!((second.cause, second.lines), (GapCause::LinkLost, None));
}

#[path = "aside_tests.rs"]
mod aside;
#[path = "heard_tests.rs"]
mod heard;
#[path = "losses_tests.rs"]
mod losses;
#[path = "turns_tests.rs"]
mod turns;
