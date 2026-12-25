use super::*;
use crate::{
    capture::{Known, Sink},
    herdr1::{
        fake_tests::{Fake, Pane as FakePane},
        find::Found,
        session::Pace,
        tape::Tape,
    },
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use yebisu_recall::model::HostId;

#[path = "witness_tests.rs"]
mod witness;

#[derive(Default)]
struct Store {
    events: BTreeMap<TerminalUid, Vec<Event>>,
    order: Vec<TerminalUid>,
    known: BTreeMap<TerminalUid, Known>,
    ended: Vec<TerminalUid>,
    /// Until when, and how many events there were.
    heard: Vec<(TerminalUid, Moment, usize)>,
    refuse: usize,
    /// How often it was asked what it knows.
    asked: usize,
}

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Store>>);

impl Memory {
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Sink for Memory {
    fn known(&mut self, uid: TerminalUid) -> crate::Result<Option<Known>> {
        self.lock().asked += 1;
        Ok(self.lock().known.get(&uid).cloned())
    }
    fn append(&mut self, uid: TerminalUid, _: Moment, event: Event) -> crate::Result<()> {
        let mut store = self.lock();
        if store.refuse > 0 {
            store.refuse -= 1;
            return Err(crate::Error::Protocol("test"));
        }
        if !store.events.contains_key(&uid) {
            store.order.push(uid);
        }
        store.events.entry(uid).or_default().push(event);
        Ok(())
    }
    fn heard(&mut self, uid: TerminalUid, until: Moment) {
        let mut store = self.lock();
        let events = store.events.get(&uid).map_or(0, Vec::len);
        store.heard.push((uid, until, events));
    }
    fn ended(&mut self, uid: TerminalUid) -> crate::Result<()> {
        self.lock().ended.push(uid);
        Ok(())
    }
}

struct Bench {
    fake: Fake,
    session: Session,
    memory: Memory,
    wall: Arc<AtomicU64>,
    wanted: Arc<AtomicBool>,
}

/// When the terminals of these tests were made, and their ids.
const MADE: u64 = 1_798_106_036_018;
const ID: &str = "term_6635e2f8b9c8b1";

impl Bench {
    fn new(panes: Vec<FakePane>) -> Self {
        let fake = Fake::new(panes);
        let memory = Memory::default();
        let wall = Arc::new(AtomicU64::new(MADE + 60_000));
        let clock = Arc::clone(&wall);
        let wanted = Arc::new(AtomicBool::new(true));
        let allowed = Arc::clone(&wanted);
        let found = Found {
            session: "default".to_owned(),
            socket: fake.socket(),
        };
        let tape = Tape::new(
            Box::new(memory.clone()),
            Arc::new(move || Moment(clock.fetch_add(1, Ordering::Relaxed))),
        );
        let wants: crate::capture::Wanted = Arc::new(move |_| allowed.load(Ordering::Relaxed));
        let session = Session::new(HostId([1; 16]), &found, Pace::default(), wants, tape);
        Self {
            fake,
            session,
            memory,
            wall,
            wanted,
        }
    }

    /// A round in which everything is due.
    fn round(&mut self) {
        self.try_round().unwrap_or_else(|e| panic!("{e}"));
    }

    fn try_round(&mut self) -> Result<()> {
        let now = Instant::now();
        self.session.list_due = now;
        for held in self.session.panes.values_mut() {
            held.due = now;
        }
        self.session.round().1
    }

    fn events(&self, at: usize) -> Vec<Event> {
        let store = self.memory.lock();
        store.events[&store.order[at]].clone()
    }

    fn terminals(&self) -> usize {
        self.memory.lock().order.len()
    }
}

fn pane() -> FakePane {
    let mut pane = FakePane::new("w1:p1", ID);
    for n in 0..20 {
        pane.print(&format!("line {n}"));
    }
    pane
}

fn causes(events: &[Event]) -> Vec<(GapCause, Option<u64>)> {
    let gaps = events.iter().filter_map(|event| match event {
        Event::Gap(gap) => Some((gap.cause, gap.lines)),
        _ => None,
    });
    gaps.collect()
}

fn written(events: &[Event]) -> String {
    let bytes = events.iter().flat_map(|event| match event {
        Event::Output(bytes) | Event::Paint { bytes, .. } => bytes.clone(),
        _ => Vec::new(),
    });
    String::from_utf8_lossy(&bytes.collect::<Vec<u8>>()).into_owned()
}

fn kinds(events: &[Event]) -> Vec<&'static str> {
    let kinds = events.iter().map(|event| match event {
        Event::Record(_) => "record",
        Event::Output(_) => "output",
        Event::Paint { .. } => "paint",
        Event::Size { .. } => "size",
        Event::Title(_) => "title",
        Event::Status(_) => "status",
        Event::Turn(_) => "turn",
        Event::Foreground(_) => "foreground",
        Event::Gap(_) => "gap",
        Event::Paused => "paused",
        Event::Resumed => "resumed",
        Event::Ended { .. } => "ended",
        Event::Clock(_) => "clock",
        Event::Compared { .. } => "compared",
    });
    kinds.collect()
}

#[test]
fn a_recording_begins_with_its_record() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let events = bench.events(0);
    assert_eq!(
        kinds(&events),
        ["record", "size", "gap", "paint", "foreground"]
    );
    assert_eq!(causes(&events), [(GapCause::BeforeRecording, None)]);
    let Event::Record(record) = &events[0] else {
        panic!("a record")
    };
    assert_eq!(
        (record.session.as_str(), record.created),
        ("work", Moment(MADE))
    );
    bench.round();
    assert_eq!(
        bench.events(0).len(),
        5,
        "nothing changed, nothing is written"
    );
}

#[test]
fn a_pane_born_while_we_watch_has_no_gap() {
    let mut bench = Bench::new(vec![]);
    bench.wall.store(MADE - 10, Ordering::Relaxed);
    bench.round();
    bench.wall.store(MADE + 100, Ordering::Relaxed);
    bench.fake.world().panes.push(pane());
    bench.round();
    assert_eq!(causes(&bench.events(0)), []);
}

#[test]
fn a_pane_that_moves_keeps_its_recording() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    bench.fake.world().pane().id = "w1:p9".to_owned();
    bench.fake.world().pane().print("after the move");
    bench.round();
    bench.round();
    assert_eq!(bench.terminals(), 1);
    let events = bench.events(0);
    let addresses: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::Record(record) => Some(record.address.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(addresses, ["w1:p1", "w1:p9"]);
    assert_eq!(kinds(&events).last(), Some(&"output"));
}

#[test]
fn a_handoff_and_a_restart_are_told_apart_by_the_process() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    // Handed over: another terminal, the same process, counters from zero.
    {
        let mut world = bench.fake.world();
        let pane = world.pane();
        pane.terminal = "term_6635e2f8b9fff2".to_owned();
        pane.revision = 0;
        pane.lines.drain(..8);
        pane.print("line 20");
    }
    bench.round();
    bench.round();
    assert_eq!(bench.terminals(), 1);
    assert_eq!(
        causes(&bench.events(0))[1..],
        [(GapCause::CoreRestarted, Some(0))]
    );
    // Restarted: the pane's id again, but nothing else.
    {
        let mut world = bench.fake.world();
        let mut next = pane();
        next.terminal = "term_6635e2f8bafff3".to_owned();
        next.shell = 101;
        world.panes = vec![next];
    }
    bench.round();
    assert_eq!(bench.terminals(), 2);
    let old = bench.events(0);
    assert_eq!(kinds(&old)[old.len() - 2..], ["gap", "ended"]);
    assert_eq!(bench.memory.lock().ended.len(), 1);
}

#[test]
fn a_pane_the_owner_excludes_is_not_read() {
    let mut bench = Bench::new(vec![pane()]);
    bench.wanted.store(false, Ordering::Relaxed);
    bench.round();
    bench.round();
    assert_eq!(bench.terminals(), 0);
    let asked = |bench: &Bench, method: &str| {
        let world = bench.fake.world();
        world
            .asked
            .iter()
            .filter(|question| question["method"] == method)
            .count()
    };
    assert_eq!(
        (
            asked(&bench, "pane.read"),
            asked(&bench, "pane.selection.read")
        ),
        (0, 0)
    );
    // Wanted from now on, and once more not. The record is what decides.
    bench.wanted.store(true, Ordering::Relaxed);
    bench.fake.world().pane().label = Some("open".to_owned());
    bench.round();
    assert_eq!(kinds(&bench.events(0))[..2], ["record", "resumed"]);
    let reads = asked(&bench, "pane.read");
    bench.wanted.store(false, Ordering::Relaxed);
    bench.fake.world().pane().label = Some("private".to_owned());
    bench.fake.world().pane().print("not for us");
    bench.round();
    bench.round();
    assert_eq!(kinds(&bench.events(0)).last(), Some(&"paused"));
    assert_eq!(asked(&bench, "pane.read"), reads);
}

#[test]
fn a_recording_that_was_ended_is_not_opened_again() {
    let mut bench = Bench::new(vec![pane()]);
    let uid = TerminalUid::new(HostId([1; 16]), "herdr1:default", ID, Moment(MADE));
    let known = Known {
        ended: true,
        ..Known::default()
    };
    bench.memory.lock().known.insert(uid, known);
    bench.round();
    assert_eq!(bench.terminals(), 1);
    assert_ne!(bench.memory.lock().order[0], uid);
}

#[test]
fn a_known_recording_goes_on() {
    let mut bench = Bench::new(vec![pane()]);
    let uid = TerminalUid::new(HostId([1; 16]), "herdr1:default", ID, Moment(MADE));
    let tail = (0..18).map(|n| format!("line {n}")).collect();
    let known = Known {
        at: Moment(MADE + 50),
        tail,
        ..Known::default()
    };
    bench.memory.lock().known.insert(uid, known);
    bench.round();
    assert_eq!(bench.memory.lock().order, [uid]);
    assert_eq!(
        causes(&bench.events(0)),
        [(GapCause::RecorderDown, Some(0))]
    );
}

/// A look says that everything before it is recorded, also one that finds nothing
/// new, but not one whose events the sink refused.
#[test]
fn the_sink_hears_until_when_a_pane_was_read() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let mut begun = bench.wall.load(Ordering::Relaxed);
    for look in 0..3 {
        begun = bench.wall.fetch_add(60_000, Ordering::Relaxed) + 60_000;
        if look == 1 {
            bench.fake.world().pane().print("one more");
        }
        bench.round();
        let heard = bench.memory.lock().heard.last().map(|heard| heard.1);
        let late = (begun - 1_000).abs_diff(heard.unwrap_or_default().0);
        assert!(late < 100, "{look}: {heard:?} is not {begun}");
    }
    bench.wall.fetch_add(60_000, Ordering::Relaxed);
    bench.fake.world().pane().print("refused");
    bench.memory.lock().refuse = 1;
    bench.round();
    let heard = bench.memory.lock().heard.last().map(|heard| heard.1);
    assert!(heard.is_some_and(|heard| heard.0 < begun), "{heard:?}");
}

#[test]
fn a_known_recording_goes_on_where_it_was_heard_last() {
    let from = |last: u64, at: u64| {
        let mut bench = Bench::new(vec![pane()]);
        let uid = TerminalUid::new(HostId([1; 16]), "herdr1:default", ID, Moment(MADE));
        let mut known = Known {
            at: Moment(MADE + at),
            tail: vec!["something else".to_owned()],
            ..Known::default()
        };
        known.last.at = Moment(MADE + last);
        bench.memory.lock().known.insert(uid, known);
        bench.round();
        let events = bench.events(0);
        let gap = events.iter().find_map(|event| match event {
            Event::Gap(gap) => Some(gap.from.0 - MADE),
            _ => None,
        });
        gap.unwrap_or_else(|| panic!("no gap in {events:?}"))
    };
    assert_eq!(from(10_000, 50_000), 50_000);
    // Its last event was written some time after the look that found it.
    assert_eq!(from(10_000, 9_000), 6_000);
    assert_eq!(from(10_000, 3_000), 3_000);
}

#[test]
fn a_refused_event_ends_the_batch_and_nothing_is_lost() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    bench.memory.lock().refuse = 1;
    bench.fake.world().pane().print("line 20");
    bench.round();
    let before = bench.events(0).len();
    bench.fake.world().pane().print("line 21");
    bench.round();
    assert_eq!(bench.events(0).len(), before, "left alone for a while");
    for held in bench.session.panes.values_mut() {
        held.reopen();
    }
    bench.round();
    let after = bench.events(0).split_off(before);
    assert_eq!(
        kinds(&after),
        ["record", "size", "gap", "paint", "foreground"]
    );
    assert_eq!(causes(&after), [(GapCause::StorageFull, Some(0))]);
}

#[test]
fn a_refused_title_costs_no_line() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let first = bench.events(0).len();
    bench.fake.world().pane().title = Some("new title".to_owned());
    bench.memory.lock().refuse = 1;
    bench.round();
    for held in bench.session.panes.values_mut() {
        held.reopen();
    }
    bench.round();
    let after = bench.events(0).split_off(first);
    assert!(after.contains(&Event::Title("new title".to_owned())));
    assert_eq!(causes(&after), [(GapCause::StorageFull, Some(0))]);
    // Only the screen is drawn again, not what scrolled out before.
    let written = written(&after);
    assert!(
        written.contains("line 19") && !written.contains("line 1\r"),
        "{written:?}"
    );
    assert!(!written.contains("line 5"), "{written:?}");
}

#[test]
fn a_pane_in_no_list_is_recorded_as_having_been_there() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    // Its id says when it was made: after the last list.
    bench.wall.fetch_add(10_000, Ordering::Relaxed);
    let made = bench.wall.load(Ordering::Relaxed) * 1000;
    let mut short = FakePane::new("w1:p2", &format!("term_{made:x}2"));
    short.label = Some("short".to_owned());
    // It is gone when the panes are listed next.
    bench.fake.say(&short.birth());
    let end = Instant::now() + Duration::from_secs(20);
    while bench.terminals() < 2 {
        assert!(Instant::now() < end, "nobody heard of it");
        bench.round();
    }
    let events = bench.events(1);
    assert_eq!(kinds(&events), ["record", "gap", "ended"]);
    assert_eq!(causes(&events), [(GapCause::FellBehind, None)]);
    let Event::Record(record) = &events[0] else {
        panic!("{:?}", events[0]);
    };
    assert_eq!(record.name.as_deref(), Some("short"));
    // Said twice, it is still one.
    bench.fake.say(&short.birth());
    std::thread::sleep(Duration::from_millis(50));
    bench.round();
    assert_eq!(bench.terminals(), 2);
}

#[test]
fn a_revision_counts_only_for_the_terminal_that_had_it() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    bench.round();
    // The last words, then a restart: the pane's id and number come again.
    let said = Moment(bench.wall.fetch_add(1000, Ordering::Relaxed));
    {
        let mut world = bench.fake.world();
        let mut next = pane();
        next.terminal = "term_6635e2f8bafff3".to_owned();
        next.shell = 101;
        assert_eq!(next.revision, world.pane().revision);
        world.panes = vec![next];
    }
    bench.round();
    let old = bench.events(0);
    let gap = old.iter().rev().find_map(|event| match event {
        Event::Gap(gap) => Some(*gap),
        _ => None,
    });
    let gap = gap.unwrap_or_else(|| panic!("no gap: {:?}", kinds(&old)));
    assert!(
        gap.from <= said && said <= gap.to,
        "{gap:?} said at {said:?}"
    );
}

#[test]
fn the_recorder_looks_once_more_before_it_stops() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let first = bench.events(0).len();
    bench.fake.world().pane().print("last words");
    bench.session.stop();
    let after = bench.events(0).split_off(first);
    assert_eq!(kinds(&after), ["output", "compared"]);
    assert!(written(&after).contains("last words"));
    // Nobody answers: from the last look on nothing is known.
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let first = bench.events(0).len();
    bench.fake.end();
    bench.session.stop();
    let after = bench.events(0).split_off(first);
    assert_eq!(causes(&after), [(GapCause::LinkLost, None)]);
}

#[test]
fn an_exclusion_says_what_was_not_read_before_it() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let first = bench.events(0).len();
    let said = Moment(bench.wall.load(Ordering::Relaxed));
    bench.fake.world().pane().print("not read");
    bench.wanted.store(false, Ordering::Relaxed);
    bench.fake.world().pane().label = Some("secret".to_owned());
    // The sink refuses it at first, and the exclusion goes on.
    bench.memory.lock().refuse = 1;
    bench.round();
    for held in bench.session.panes.values_mut() {
        held.reopen();
    }
    bench.round();
    let after = bench.events(0).split_off(first);
    assert_eq!(kinds(&after), ["gap", "output", "paused"]);
    let Event::Gap(gap) = after[0] else {
        panic!("{:?}", after[0]);
    };
    assert!(gap.from <= said && said <= gap.to && gap.lines.is_none());
    // The pane ends before the exclusion does: nothing more is said of it.
    bench.fake.world().panes.clear();
    bench.round();
    let after = bench.events(0).split_off(first + 3);
    assert_eq!(kinds(&after), ["ended"]);
}

#[test]
fn a_clock_that_steps_back_is_said_in_every_recording() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    bench.wall.store(MADE - 500_000, Ordering::Relaxed);
    bench.fake.world().pane().print("line 20");
    bench.round();
    let events = bench.events(0);
    assert_eq!(kinds(&events)[5..], ["clock", "output"]);
}

#[test]
fn a_server_that_is_away_for_a_moment_loses_nothing() {
    let mut bench = Bench::new(vec![pane()]);
    bench.round();
    let events = bench.events(0).len();
    bench.fake.end();
    let gone = bench.try_round();
    for _ in 0..20 {
        let _ = bench.try_round();
    }
    assert_eq!(
        bench.session.round().0,
        Duration::from_secs(2),
        "asked less often"
    );
    assert!(gone.is_err_and(|error| error.is_absence()));
    assert_eq!(bench.session.panes(), 1);
    bench.fake.start();
    bench.fake.world().pane().print("line 20");
    bench.round();
    let after = bench.events(0).split_off(events);
    assert_eq!(kinds(&after), ["output"]);
    // Away for good: its programs went with it.
    bench.session.end_all("server stopped");
    assert_eq!(kinds(&bench.events(0)).last(), Some(&"ended"));
    assert_eq!(bench.session.panes(), 0);
}

#[test]
fn a_pane_that_makes_no_sense_does_not_stop_the_others() {
    let mut strange = FakePane::new("w1:p2", "term_6635e2f8b9ccc2");
    strange.rows = 0;
    let mut bench = Bench::new(vec![strange, pane()]);
    bench.round();
    bench.round();
    assert_eq!(bench.terminals(), 2);
    let read = (0..2).filter(|at| kinds(&bench.events(*at)).contains(&"paint"));
    assert_eq!(read.count(), 1);
}

#[test]
fn agents_and_titles_reach_their_terminal() {
    let mut bench = Bench::new(vec![pane()]);
    bench.fake.world().agents = vec![json!({
        "terminal_id": ID, "agent": "claude", "agent_status": "working", "state_change_seq": 1,
        "workspace_id": "w1", "tab_id": "w1:t1", "pane_id": "w1:p1", "focused": true, "revision": 0,
    })];
    bench.fake.world().pane().title = Some("fix the parser".to_owned());
    bench.round();
    let events = bench.events(0);
    assert!(events.contains(&Event::Title("fix the parser".to_owned())));
    assert!(kinds(&events).contains(&"status"));
}

#[test]
fn the_server_gets_time_to_rest() {
    let mut bench = Bench::new(vec![pane()]);
    // Work far beyond the share is paid off by longer pauses.
    let work = Duration::from_secs(3);
    let first = bench.session.pay(work, Duration::from_millis(10));
    assert!(first >= Duration::from_secs(2), "{first:?}");
    let mut paid = first;
    let mut last = first;
    for _ in 0..40 {
        last = bench.session.pay(Duration::ZERO, Duration::from_millis(10));
        paid += last;
    }
    assert!(
        last <= Duration::from_millis(250),
        "the debt ends: {last:?}"
    );
    assert!(paid >= Duration::from_secs(16), "{paid:?}");
}
