//! A whole session whose every fallback is a minute away: whatever it does
//! in time, an event made it do.
use super::{
    Command, Discovery, Session, SessionTarget,
    fake_core::{FakeCore, NEVER, SOON},
    herdr_doc_sync::{DOC_POLL, DocPlan, DocSource},
    receipt::ReceiptPlan,
    space_fleet::Fleet,
    status::{PollPlan, STATUS_GAP, StatusSource},
    worker::WorkerPlan,
};
use crate::{live::Live, shell::single_pane::Mailbox};
use sheprd_backend::{ClientPaneInputEvent, Size};
use sheprd_core_client::{Method, frame::Kind};
use std::{
    cell::Cell,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

/// Far below the fallbacks, generous for a loaded host.
const PROMPT: Duration = Duration::from_secs(2);

/// Every thread of the application's sessions, the worker without a
/// fallback worth the name.
fn plans(receipts: ReceiptPlan, idle: Duration) -> (PollPlan, DocPlan, WorkerPlan) {
    let status = PollPlan {
        source: StatusSource::Core,
        period: STATUS_GAP,
    };
    let doc = DocPlan {
        source: DocSource::Core,
        period: DOC_POLL,
    };
    (status, doc, WorkerPlan { receipts, idle })
}

struct Bench {
    session: Option<Session>,
    inbox: Arc<Mutex<Live>>,
    /// The `Command::Input`s sent.
    inputs: Cell<u64>,
}

impl Bench {
    fn start(
        connect: impl FnOnce() -> crate::Result<super::Backend> + Send + 'static,
        idle: Duration,
    ) -> Self {
        let inbox = Arc::new(Mutex::new(Live::default()));
        let target = SessionTarget {
            host: "event-driven".into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let session = Session::start_worker(
            target,
            (1, inbox.clone()),
            connect,
            None,
            Mailbox::detached(),
            plans(ReceiptPlan::Ask, idle),
            Discovery::default(),
        );
        Self {
            session: Some(session.unwrap_or_else(|e| panic!("start: {e}"))),
            inbox,
            inputs: Cell::new(0),
        }
    }

    /// A session on `FakeCore`, its first terminal painted; its channel.
    fn fake() -> (Self, FakeCore, u32) {
        let (client, core) = FakeCore::pair();
        let bench = Self::start(
            move || super::Backend::layered(client, NEVER, (1000, 0), |stream| stream),
            NEVER,
        );
        let _ = core.request(Method::TerminalAttach);
        // The attach's channel is the last one opened by then or before the
        // two subscriptions: the one a resize names.
        bench.send(Command::Resize(size(40, 6)));
        let channel = core.stream(Kind::Resize).1.channel;
        core.send(channel, Kind::Data, b"$ ");
        bench.wait("the first paint", |live| screen(live).starts_with('$'));
        (bench, core, channel)
    }

    fn session(&self) -> &Session {
        self.session.as_ref().unwrap_or_else(|| panic!("ended"))
    }

    fn live(&self) -> Live {
        let live = self.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        live.clone()
    }

    fn send(&self, command: Command) {
        let input = matches!(command, Command::Input(..));
        self.inputs.set(self.inputs.get() + u64::from(input));
        let sent = self.session().send(command);
        sent.unwrap_or_else(|e| panic!("send: {e}"));
    }

    fn text(&self, text: &str) {
        let destination = crate::terminal_input::destination(&self.live(), 1);
        self.send(Command::Input(
            destination.unwrap_or_else(|| panic!("no destination")),
            ClientPaneInputEvent::TextCommit(text.into()),
        ));
    }

    /// How long `done` took to come true.
    #[track_caller]
    fn wait(&self, what: &str, done: impl Fn(&Live) -> bool) -> Duration {
        let started = Instant::now();
        while !done(&self.live()) {
            let live = self.live();
            assert!(
                started.elapsed() < SOON,
                "{what}: {:?} {:?}",
                live.status,
                screen(&live)
            );
            std::thread::sleep(Duration::from_micros(200));
        }
        started.elapsed()
    }
}

fn size(cols: u16, rows: u16) -> Size {
    Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"))
}

fn screen(live: &Live) -> String {
    let cells = live.surface.iter().flat_map(|surface| &surface.frame.cells);
    cells.map(|cell| cell.symbol.as_str()).collect()
}

/// A new pause of at most `most` microseconds, the same in every run.
struct Pauses(u64);
impl Pauses {
    fn next(&mut self, most: u64) -> Duration {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        Duration::from_micros(self.0 % most)
    }
}

/// Keys at random moments, against output and calls at random moments: each
/// reaches the core once, in its place, and is counted.
#[test]
fn no_key_is_lost_doubled_or_moved() {
    const KEYS: u32 = 4000;
    let (bench, core, channel) = Bench::fake();
    let started = Instant::now();
    let mut expected = String::new();
    let out = core.out();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut pauses = Pauses(7);
            for line in 0..600 {
                std::thread::sleep(pauses.next(4000));
                out.send(channel, Kind::Data, format!("\r{line}").as_bytes());
            }
        });
        let mut pauses = Pauses(0x9e37_79b9_7f4a_7c15);
        for key in 0..KEYS {
            let text = char::from_u32(0x3041 + key % 80).unwrap_or('x').to_string();
            bench.text(&text);
            expected.push_str(&text);
            std::thread::sleep(pauses.next(700));
        }
    });
    let mut typed = Vec::new();
    while typed.len() < expected.len() {
        let (_, frame) = core.stream(Kind::Data);
        assert_eq!(frame.channel, channel);
        typed.extend(frame.payload);
    }
    assert_eq!(String::from_utf8_lossy(&typed), expected);
    bench.wait("the last receipt", |live| live.received == u64::from(KEYS));
    assert_eq!(bench.inputs.get(), u64::from(KEYS));
    assert!(started.elapsed() < NEVER, "a fallback was waited for");
    std::thread::sleep(Duration::from_millis(50));
    let more = core.seen.try_iter().flatten();
    assert!(
        !more
            .into_iter()
            .any(|(_, f)| f.channel == channel && f.kind == Kind::Data)
    );
}

/// One key at a time, each long after the last: the wire and the screen
/// follow at once, both ways, with nothing else going on.
#[test]
fn a_key_and_its_echo_wait_for_nothing() {
    let (bench, core, channel) = Bench::fake();
    let mut line = String::from("$ ");
    let mut slowest = Duration::ZERO;
    for key in "event driven".chars() {
        std::thread::sleep(Duration::from_millis(20));
        let started = Instant::now();
        bench.text(&key.to_string());
        let (_, frame) = core.stream(Kind::Data);
        assert_eq!(frame.payload, key.to_string().as_bytes());
        core.send(channel, Kind::Data, &frame.payload);
        line.push(key);
        bench.wait("the echo", |live| screen(live).starts_with(&line));
        slowest = slowest.max(started.elapsed());
    }
    assert!(slowest < PROMPT, "{slowest:?}");
}

/// The hint is that of the screen it comes with: a prompt that turns echo
/// off changes no cell and is published all the same.
#[test]
fn the_typing_hint_comes_with_its_screen() {
    let (bench, core, channel) = Bench::fake();
    let modes = |live: &Live| (live.typing.bracketed_paste, live.typing.alternate_screen);
    assert_eq!(modes(&bench.live()), (Some(false), Some(false)));
    core.send(channel, Kind::Data, b"\x1b[?2004h");
    bench.wait("a line editor", |live| {
        modes(live) == (Some(true), Some(false))
    });
    let before = bench.live();
    core.send(channel, Kind::Data, b"\x1b[?2004l");
    let took = bench.wait("read -s", |live| modes(live) == (Some(false), Some(false)));
    assert!(took < PROMPT, "{took:?}");
    let after = bench.live();
    assert_eq!(screen(&before), screen(&after));
    let revision = |live: &Live| live.surface.as_ref().map(|s| s.surface_revision);
    assert!(
        revision(&after) > revision(&before),
        "a hint of its own surface"
    );
    // A synchronized update holds its cells and its modes together.
    core.send(channel, Kind::Data, b"\x1b[?2026h\x1b[?1049h\x1b[Hnew");
    std::thread::sleep(Duration::from_millis(40));
    let held = bench.live();
    assert_eq!(
        (modes(&held).1, screen(&held)),
        (Some(false), screen(&after))
    );
    let took = bench.wait("the release", |live| screen(live).starts_with("new"));
    assert_eq!(modes(&bench.live()).1, Some(true));
    assert!(
        took < PROMPT,
        "released by the clock, not a fallback: {took:?}"
    );
}

#[test]
fn the_programs_name_reaches_the_hint() {
    let (bench, core, _) = Bench::fake();
    assert_eq!(bench.live().typing.program, None);
    // Both subscriptions hear it, as on a real core.
    let seconds = Instant::now() + SOON;
    let mut seq = 0;
    while bench.live().typing.program.as_deref() != Some("vim") {
        seq += 1;
        for channel in 1..=core.channel() {
            let vim = serde_json::json!({"argv": ["vim"], "cwd": "/", "name": "vim", "pid": 7});
            core.event(channel, seq, "t1", "foreground", vim);
        }
        assert!(Instant::now() < seconds);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Input for a pane that is gone is dropped, and still counted, so the
/// view's own count of what it sent never drifts from the receipts'.
#[test]
fn a_refused_key_is_counted_and_not_written() {
    let (bench, core, channel) = Bench::fake();
    let old = crate::terminal_input::destination(&bench.live(), 1);
    let mut old = old.unwrap_or_else(|| panic!("no destination"));
    old.epoch += 7;
    let event = ClientPaneInputEvent::TextCommit("stale".into());
    bench.send(Command::Input(old, event));
    bench.text("k");
    let (_, frame) = core.stream(Kind::Data);
    assert_eq!((frame.channel, &frame.payload[..]), (channel, &b"k"[..]));
    bench.wait("the receipt", |live| live.received == 2);
}

#[test]
fn stopping_ends_every_thread_and_the_link_at_once() {
    let (mut bench, core, _) = Bench::fake();
    let session = bench.session.take().unwrap_or_else(|| panic!("ended"));
    let finished = session.finished.clone();
    let started = Instant::now();
    drop(session);
    assert!(core.ended().duration_since(started) < PROMPT);
    while !finished.load(Ordering::Acquire) {
        assert!(started.elapsed() < PROMPT, "{:?}", started.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_lost_link_reaches_the_view_at_once() {
    let (bench, core, _) = Bench::fake();
    let started = Instant::now();
    core.hang_up();
    bench.wait("the end", |live| !live.connected);
    assert!(started.elapsed() < PROMPT, "{:?}", started.elapsed());
}

/// Voluntary context switches so far of the threads that carry a session.
#[cfg(target_os = "linux")]
fn wakeups() -> u64 {
    let tasks = std::fs::read_dir("/proc/self/task");
    let mut total = 0;
    for task in tasks.into_iter().flatten().flatten() {
        let status = std::fs::read_to_string(task.path().join("status")).unwrap_or_default();
        let field = |name: &str| status.lines().find_map(|line| line.strip_prefix(name));
        let name = field("Name:").unwrap_or_default().trim();
        if name.starts_with("yebisu-") || name == "herdr-core" {
            let count = field("voluntary_ctxt_switches:").unwrap_or_default();
            total += count.trim().parse::<u64>().unwrap_or(0);
        }
    }
    total
}

/// A connected session at rest, all its threads together, as the
/// application runs it. The whole process is counted, so it runs alone: the
/// test below starts it.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "started by an_idle_session_wakes_less_than_five_times_a_second"]
fn idle_wakeups_alone() {
    let (client, core) = FakeCore::pair();
    let connect = move || super::Backend::over(client);
    let _bench = Bench::start(connect, WorkerPlan::default().idle);
    let _ = core.request(Method::TerminalAttach);
    for channel in 1..=3 {
        core.send(channel, Kind::Data, b"\n");
    }
    std::thread::sleep(Duration::from_secs(1));
    let (before, started) = (wakeups(), Instant::now());
    std::thread::sleep(Duration::from_secs(10));
    let rate = wakeups().saturating_sub(before) as f64 / started.elapsed().as_secs_f64();
    println!("idle wakeups/s: {rate:.2}");
    assert!(rate < 5.0, "{rate:.2} wakeups/s");
}

#[cfg(target_os = "linux")]
#[test]
fn an_idle_session_wakes_less_than_five_times_a_second() {
    let binary = std::env::current_exe().unwrap_or_else(|e| panic!("{e}"));
    let name = "core::event_driven_tests::idle_wakeups_alone";
    #[allow(clippy::disallowed_methods)]
    let output = std::process::Command::new(binary)
        .args([
            name,
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .output()
        .unwrap_or_else(|e| panic!("{e}"));
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{printed}");
    assert!(
        printed.contains("idle wakeups/s:"),
        "nothing ran: {printed}"
    );
}

/// The real core: every key of a long, uneven burst is in the file the
/// program wrote, and more than a mebibyte of output comes through.
#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn a_real_core_gets_every_key_and_sends_every_byte() {
    const SPACE: &str = "default";
    let mut fleet = Fleet::start();
    fleet.add(SPACE);
    let backend = fleet.bridge_with(SPACE, NEVER);
    let bench = Bench::start(move || Ok(backend), NEVER);
    bench.send(Command::Resize(size(100, 30)));
    bench.wait("the shell", |live| screen(live).contains(['$', '#']));
    bench.text("stty -echo; cat > \"$HOME/typed\"; stty echo; echo DO''NE\r");
    std::thread::sleep(Duration::from_millis(300));
    let mut pauses = Pauses(99);
    let mut expected = String::new();
    for key in 0..3000_u32 {
        let text = match key % 50 {
            49 => "\r".to_owned(),
            _ => char::from_u32(0x61 + key % 26).unwrap_or('x').to_string(),
        };
        bench.text(&text);
        expected.push_str(&text.replace('\r', "\n"));
        std::thread::sleep(pauses.next(1500));
    }
    let inputs = bench.inputs.get();
    bench.wait("the last receipt", |live| live.received == inputs);
    bench.text("\u{4}");
    bench.wait("the program's end", |live| screen(live).contains("DONE"));
    let typed = std::fs::read_to_string(fleet.home().join("typed"));
    assert_eq!(typed.unwrap_or_else(|e| panic!("typed: {e}")), expected);

    let started = Instant::now();
    bench.text("seq 1 300000; echo LA''ST\r");
    bench.wait("two mebibytes", |live| screen(live).contains("LAST"));
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
}
