//! What a key and its echo wait for inside yebisu, measured on the real
//! worker (`Session` as the app starts it, with the status and document
//! reads) against a real herdr-core, through a proxy that stamps every
//! frame. Opt in like `live_core_tests.rs`:
//! `YEBISU_HERDR_CORE_TEST_BINARY=... cargo test -p yebisu typing_latency --
//! --ignored --nocapture --test-threads=1`. `docs/typing-latency.md` holds
//! the numbers.
use super::{
    Command, Discovery, Session, SessionTarget, herdr_doc_sync, receipt::ReceiptPlan,
    space_fleet::Fleet, status, worker::WorkerPlan,
};
use crate::live::Live;
use sheprd_backend::{ClientPaneInputEvent, Size};
use sheprd_core_client::frame::{Decoder, Kind};
use std::{
    cell::Cell,
    collections::BTreeMap,
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    process::{Child, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

#[cfg(not(target_os = "ios"))]
#[path = "typing_latency_tests/et_link.rs"]
mod et_link;

const SPACE: &str = "default";
const BOUND: Duration = Duration::from_secs(10);

/// One frame as the proxy saw it: read from the client (up), or about to be
/// written to it (down).
struct Seen {
    at: Instant,
    channel: u32,
    kind: Kind,
    bytes: Vec<u8>,
}

/// Starts the session's connection on the worker's thread, as a dial does.
type Connect = Box<dyn FnOnce() -> crate::Result<super::Backend> + Send>;

/// `hc connect` with a stamping relay between it and the client.
struct Proxy {
    child: Child,
    up: Receiver<Seen>,
    down: Receiver<Seen>,
    ends: Vec<UnixStream>,
    #[cfg(not(target_os = "ios"))]
    _etserver: Option<et_link::Served>,
}

/// Cuts one direction into frames and passes each on with its time.
struct Tap {
    decoder: Decoder,
    hello: bool,
    seen: Sender<Seen>,
}

impl Tap {
    fn new(seen: Sender<Seen>) -> Self {
        Self {
            decoder: Decoder::default(),
            hello: true,
            seen,
        }
    }

    fn pass(&mut self, at: Instant, mut bytes: &[u8]) {
        if self.hello {
            let Some(end) = bytes.iter().position(|byte| *byte == b'\n') else {
                return;
            };
            self.hello = false;
            bytes = &bytes[end + 1..];
        }
        self.decoder.push(bytes);
        while let Ok(Some(frame)) = self.decoder.next_frame() {
            let _ = self.seen.send(Seen {
                at,
                channel: frame.channel,
                kind: frame.kind,
                bytes: frame.payload,
            });
        }
    }
}

/// A thread of the probe's own.
fn probe(name: &str, run: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new().name(name.into()).spawn(run);
    assert!(spawned.is_ok(), "{name}");
}

fn relay(name: &str, mut from: UnixStream, mut to: UnixStream, seen: Sender<Seen>) {
    probe(name, move || {
        let mut tap = Tap::new(seen);
        let mut buffer = vec![0; 256 << 10];
        while let Ok(count) = from.read(&mut buffer) {
            let at = Instant::now();
            if count == 0 || to.write_all(&buffer[..count]).is_err() {
                break;
            }
            tap.pass(at, &buffer[..count]);
        }
        let _ = to.shutdown(Shutdown::Both);
    });
}

fn pair() -> (UnixStream, UnixStream) {
    UnixStream::pair().unwrap_or_else(|e| panic!("pair: {e}"))
}

fn clone(stream: &UnixStream) -> UnixStream {
    stream.try_clone().unwrap_or_else(|e| panic!("clone: {e}"))
}

/// `hc connect` in the fleet's space, and its standard input and output.
fn hc(fleet: &Fleet) -> (Child, UnixStream) {
    let (far, theirs) = pair();
    let child = fleet
        .command(SPACE)
        .args(["connect", "--session", SPACE])
        .stdin(Stdio::from(std::os::fd::OwnedFd::from(clone(&theirs))))
        .stdout(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("hc connect: {e}"));
    (child, far)
}

impl Proxy {
    /// Through a socket pair, as `herdr-ssh` hands an SSH channel over.
    fn ssh(fleet: &Fleet) -> (Self, Connect) {
        let (client, near) = pair();
        let (child, far) = hc(fleet);
        let ends = vec![clone(&near), clone(&far)];
        let ((sent, up), (received, down)) = (channel(), channel());
        relay("probe-up", clone(&near), clone(&far), sent);
        relay("probe-down", far, near, received);
        let proxy = Self {
            child,
            up,
            down,
            ends,
            #[cfg(not(target_os = "ios"))]
            _etserver: None,
        };
        (proxy, Box::new(move || connect(client)))
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        for end in &self.ends {
            let _ = end.shutdown(Shutdown::Both);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The client's stream as the app reads an SSH channel's.
fn connect(client: UnixStream) -> crate::Result<super::Backend> {
    client.set_write_timeout(Some(Duration::from_secs(5)))?;
    super::Backend::over(client)
}

struct Bench {
    session: Session,
    inbox: Arc<Mutex<Live>>,
    /// The `Command::Input`s sent.
    inputs: Cell<u64>,
    // Before the fleet: the core ends after its client.
    proxy: Proxy,
    _fleet: Fleet,
}

impl Bench {
    fn start(carrier: fn(&Fleet) -> (Proxy, Connect)) -> Self {
        let mut fleet = Fleet::start();
        fleet.add(SPACE);
        let (proxy, connect) = carrier(&fleet);
        let inbox = Arc::new(Mutex::new(Live::default()));
        let session = Session::start_worker(
            SessionTarget {
                host: "typing-latency".into(),
                name: SPACE.into(),
                focus: None,
                expected_core_id: None,
                initial_doc_selection: None,
            },
            (1, inbox.clone()),
            connect,
            None,
            crate::shell::single_pane::Mailbox::detached(),
            (
                status::PollPlan {
                    source: status::StatusSource::Core,
                    period: status::STATUS_GAP,
                },
                herdr_doc_sync::DocPlan {
                    source: herdr_doc_sync::DocSource::Core,
                    period: herdr_doc_sync::DOC_POLL,
                },
                WorkerPlan {
                    receipts: ReceiptPlan::Ask,
                    ..WorkerPlan::default()
                },
            ),
            Discovery::default(),
        )
        .unwrap_or_else(|e| panic!("start: {e}"));
        let bench = Self {
            session,
            inbox,
            inputs: Cell::new(0),
            proxy,
            _fleet: fleet,
        };
        bench.send(Command::Resize(
            Size::new(100, 30).unwrap_or_else(|e| panic!("size: {e}")),
        ));
        bench.wait("the first pane", |live| {
            live.connected && live.surface.is_some()
        });
        bench
    }

    fn live(&self) -> Live {
        self.inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn send(&self, command: Command) {
        let input = matches!(command, Command::Input(..));
        self.inputs.set(self.inputs.get() + u64::from(input));
        self.session
            .send(command)
            .unwrap_or_else(|e| panic!("send: {e}"));
    }

    fn text(&self, text: &str) {
        let destination = crate::terminal_input::destination(&self.live(), 1)
            .unwrap_or_else(|| panic!("no destination"));
        self.send(Command::Input(
            destination,
            ClientPaneInputEvent::TextCommit(text.into()),
        ));
    }

    #[track_caller]
    fn wait(&self, what: &str, done: impl Fn(&Live) -> bool) {
        let deadline = Instant::now() + BOUND;
        while !done(&self.live()) {
            assert!(Instant::now() < deadline, "{what}: {}", self.live().status);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The focused pane runs `cat`, so the tty alone echoes.
    fn cat(&self) {
        self.text("exec cat\r");
        std::thread::sleep(Duration::from_millis(400));
        self.text("\r");
        std::thread::sleep(Duration::from_millis(200));
        while self.proxy.up.try_recv().is_ok() {}
        while self.proxy.down.try_recv().is_ok() {}
    }

    /// Types `count` keys at random phases and returns, for each, the time to
    /// the wire, from the wire to the inbox, and the whole.
    fn keys(&self, count: usize) -> [Vec<f64>; 3] {
        let mut out = [const { Vec::new() }; 3];
        let mut random = 0x9e37_79b9_7f4a_7c15_u64;
        let mut line = String::new();
        for index in 0..count {
            // xorshift: any phase of an 8, 10, 16 or 33 ms timer.
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            std::thread::sleep(Duration::from_micros(17_000 + random % 24_000));
            if line.len() == 40 {
                self.text("\r");
                std::thread::sleep(Duration::from_millis(60));
                while self.proxy.up.try_recv().is_ok() {}
                while self.proxy.down.try_recv().is_ok() {}
                line.clear();
            }
            let key = char::from(b'a' + u8::try_from(index % 26).unwrap_or(0));
            line.push(key);
            let destination = crate::terminal_input::destination(&self.live(), 1)
                .unwrap_or_else(|| panic!("no destination"));
            let sent = Instant::now();
            self.send(Command::Input(
                destination,
                ClientPaneInputEvent::TextCommit(key.into()),
            ));
            let wire = expect(&self.proxy.up, |seen| {
                seen.bytes == key.to_string().as_bytes()
            });
            let echo = expect(&self.proxy.down, |seen| {
                seen.bytes.contains(&u8::try_from(key).unwrap_or(0))
            });
            let shown = loop {
                let live = self.live();
                if shows(&live, &line) {
                    break Instant::now();
                }
                assert!(sent.elapsed() < BOUND, "{line:?} never shown");
                std::thread::sleep(Duration::from_micros(20));
            };
            for (list, (from, to)) in
                out.iter_mut()
                    .zip([(sent, wire), (echo, shown), (sent, shown)])
            {
                list.push(to.saturating_duration_since(from).as_secs_f64() * 1e3);
            }
        }
        out
    }
}

/// Whether a row of the screen shows `line` with the cursor after it.
fn shows(live: &Live, line: &str) -> bool {
    let Some(surface) = &live.surface else {
        return false;
    };
    let frame = &surface.frame;
    let Some(cursor) = &frame.cursor else {
        return false;
    };
    let start = usize::from(cursor.y) * usize::from(frame.width);
    let end = start + usize::from(cursor.x);
    frame.cells.get(start..end).is_some_and(|cells| {
        let text = cells.iter().map(|c| c.symbol.as_str()).collect::<String>();
        text.ends_with(line)
    })
}

/// The time of the next terminal frame that `matches`.
#[track_caller]
fn expect(frames: &Receiver<Seen>, matches: impl Fn(&Seen) -> bool) -> Instant {
    loop {
        let seen = frames
            .recv_timeout(BOUND)
            .unwrap_or_else(|e| panic!("frame: {e}"));
        // Not an event line of a subscription, which may hold any letter.
        let terminal = seen.channel != 0 && !seen.bytes.starts_with(b"{");
        if terminal && seen.kind == Kind::Data && matches(&seen) {
            return seen.at;
        }
    }
}

fn row(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |part: f64| {
        let last = times.len().saturating_sub(1);
        times.get((last as f64 * part).round() as usize).copied()
    };
    let mean = times.iter().sum::<f64>() / times.len().max(1) as f64;
    println!(
        "| {what} | {} | {mean:.2} | {:.2} | {:.2} | {:.2} |",
        times.len(),
        at(0.5).unwrap_or_default(),
        at(0.95).unwrap_or_default(),
        at(1.0).unwrap_or_default(),
    );
}

/// Voluntary context switches so far, by thread.
fn switches() -> BTreeMap<(String, String), u64> {
    let mut found = BTreeMap::new();
    for task in std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
    {
        let status = std::fs::read_to_string(task.path().join("status")).unwrap_or_default();
        let field = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .map(|value| value.trim().to_owned())
        };
        if let (Some(name), Some(count)) = (field("Name:"), field("voluntary_ctxt_switches:")) {
            let id = task.file_name().to_string_lossy().into_owned();
            found.insert((name, id), count.parse().unwrap_or(0));
        }
    }
    found
}

/// The real core answers the request behind a key though the program neither
/// echoes nor even reads it, and is asked nothing while nobody types.
#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn receipts_come_from_the_core_and_never_overtake_a_key() {
    const KEYS: usize = 200;
    let bench = Bench::start(Proxy::ssh);
    let asks = |seen: &Seen| {
        let method: &[u8] = b"\"terminal.get\"";
        seen.channel == 0 && seen.bytes.windows(method.len()).any(|part| part == method)
    };
    let received = |what: &str| {
        let (inputs, started) = (bench.inputs.get(), Instant::now());
        while bench.live().received < inputs {
            assert!(started.elapsed() < BOUND, "{what}");
            std::thread::sleep(Duration::from_micros(20));
        }
        assert_eq!(bench.live().received, inputs, "{what}");
    };
    bench.text("stty -echo; exec sleep 600\r");
    received("the command");
    std::thread::sleep(Duration::from_millis(500));
    while bench.proxy.up.try_recv().is_ok() {}
    while bench.proxy.down.try_recv().is_ok() {}
    let mut times = Vec::new();
    for _ in 0..KEYS {
        let sent = Instant::now();
        bench.text("k");
        received("a key nobody reads");
        times.push(sent.elapsed().as_secs_f64() * 1e3);
    }
    // One request behind each key, with every key so far before it.
    let (mut keys, mut asked) = (0, Vec::new());
    for seen in bench.proxy.up.try_iter() {
        if seen.channel != 0 && seen.kind == Kind::Data {
            keys += 1;
        } else if asks(&seen) {
            asked.push(keys);
        }
    }
    assert_eq!(asked, (1..=KEYS).collect::<Vec<_>>());
    let shown = bench.proxy.down.try_iter().any(|seen| {
        seen.channel != 0
            && !seen.bytes.is_empty()
            && seen.kind == Kind::Data
            && !seen.bytes.starts_with(b"{")
    });
    assert!(!shown, "fixture: the program echoed");
    println!("| ms | keys | mean | p50 | p95 | max |\n|---|---|---|---|---|---|");
    row("send to receipt, no echo", times);
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        !bench.proxy.up.try_iter().any(|seen| asks(&seen)),
        "asked at rest"
    );
}

#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn typing_latency_and_idle_wakeups() {
    measure(Bench::start(Proxy::ssh));
}

/// The same over ET: the app's own client against `yebisu-et`'s fake
/// etserver on localhost.
#[cfg(not(target_os = "ios"))]
#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn typing_latency_and_idle_wakeups_over_et() {
    measure(Bench::start(Proxy::et));
}

fn measure(bench: Bench) {
    println!("| ms | keys | mean | p50 | p95 | max |\n|---|---|---|---|---|---|");
    for panes in 1..=2 {
        if panes == 2 {
            bench.send(Command::Split);
            bench.wait("two panes", |live| {
                live.surface.as_ref().is_some_and(|s| s.panes.len() == 2)
                    && live.status.contains("active 2")
            });
            std::thread::sleep(Duration::from_millis(300));
        }
        bench.cat();
        let [wire, inbox, whole] = bench.keys(300);
        row(&format!("send to wire, {panes} pane(s)"), wire);
        row(&format!("wire to inbox, {panes} pane(s)"), inbox);
        row(&format!("send to inbox, {panes} pane(s)"), whole);
    }
    std::thread::sleep(Duration::from_secs(1));
    let (before, started) = (switches(), Instant::now());
    std::thread::sleep(Duration::from_secs(10));
    let (after, took) = (switches(), started.elapsed().as_secs_f64());
    println!("| thread, idle | wakeups/s |\n|---|---|");
    let mut total = 0.0;
    for ((name, id), count) in &after {
        let had = before.get(&(name.clone(), id.clone())).unwrap_or(&0);
        let rate = count.saturating_sub(*had) as f64 / took;
        println!("| {name} | {rate:.2} |");
        // `herdr-core` is the SDK's reader; the rest here is the probe's own.
        if name.starts_with("yebisu-") || name == "herdr-core" {
            total += rate;
        }
    }
    println!("| yebisu's threads | {total:.2} |");
}
