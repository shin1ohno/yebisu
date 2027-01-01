//! The production Herdr 2 client against the practice core.
use super::super::tests::{
    Rig, commit, hosts_acts, inputs, key, phase, png, press, requests, rows, text,
};
use super::*;
use crate::device_check::tap::{Tape, tests::turn};
use sheprd_backend::{
    Backend as _, ClientKeyCode, ClientKeyKind, ClientMouseKind, ClientMousePosition,
    ClientPaneInputEvent, FrameData, KeyReporting, Role, Size, Spawn, SurfaceUpdate, Terminal as _,
    TerminalId,
};
use sheprd_core_client::{CoreBackend, CoreTerminal, Error};
use std::{io::Write as _, time::Duration};
use yebisu_check::event::{Event, KeyPhase, Received};

const CONTROL: u8 = 2;
const LIMIT: Duration = Duration::from_secs(20);

pub(super) fn dial() -> CoreBackend {
    super::super::dial_herdr2("h2", "default").unwrap_or_else(|e| panic!("{e}"))
}

/// One attached terminal, drawn by the app's own emulator.
pub(super) struct Viewer {
    terminal: CoreTerminal,
    frame: Option<FrameData>,
    keys: KeyReporting,
    pub(super) history: usize,
    ended: bool,
    pub(super) lost: bool,
}

impl Viewer {
    #[track_caller]
    pub(super) fn attach(core: &CoreBackend, address: &str, cols: u16, rows: u16) -> Self {
        let id = TerminalId::new(address).unwrap_or_else(|e| panic!("{e}"));
        let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("{e}"));
        let terminal = core.attach(&id, size, Role::Active);
        let mut viewer = Self {
            terminal: terminal.unwrap_or_else(|e| panic!("{address}: {e}")),
            frame: None,
            keys: KeyReporting::default(),
            history: 0,
            ended: false,
            lost: false,
        };
        viewer.wait("the first paint", |viewer| viewer.frame.is_some());
        viewer
    }

    #[track_caller]
    pub(super) fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}: {:?}", self.lines());
            let updates = match self.terminal.next(Duration::from_millis(50)) {
                Ok(updates) => updates,
                Err(Error::Lost) => {
                    self.lost = true;
                    continue;
                }
                Err(error) => panic!("{what}: {error}"),
            };
            for update in updates {
                match update {
                    SurfaceUpdate::Frame(frame) => self.frame = Some(frame),
                    SurfaceUpdate::Rows { cursor, rows } => {
                        let Some(frame) = &mut self.frame else {
                            panic!("rows before a frame");
                        };
                        for row in rows {
                            let start = usize::from(row.y) * usize::from(frame.width);
                            let start = start + usize::from(row.x);
                            frame.cells[start..start + row.cells.len()]
                                .clone_from_slice(&row.cells);
                        }
                        frame.cursor = cursor;
                    }
                    SurfaceUpdate::KeyReporting(keys) => self.keys = keys,
                    SurfaceUpdate::Scroll(scroll) => self.history = scroll.history,
                    SurfaceUpdate::Ended(_) => self.ended = true,
                    _ => {}
                }
            }
        }
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let frame = self.frame.as_ref();
        frame.map_or_else(Vec::new, |f| rows(f, (0, 0, f.width, f.height)))
    }

    #[track_caller]
    pub(super) fn wait_line(&mut self, line: &str) {
        self.wait(line, |viewer| viewer.lines().iter().any(|row| row == line));
    }

    #[track_caller]
    pub(super) fn input(&mut self, event: ClientPaneInputEvent) {
        self.terminal
            .input(&event)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    pub(super) fn run(&mut self, line: &str) {
        self.input(commit(line));
        self.input(press(ClientKeyCode::Enter, 0));
    }
}

fn at(pane: &str, what: Received) -> (String, Received) {
    (format!("h2/{pane}"), what)
}

#[test]
fn typing_reaches_the_shell_and_the_record_as_it_was_sent() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.wait_line("h2/p1 $");
    app.input(commit("echo "));
    app.input(commit("日本語👩\u{200d}💻"));
    app.input(press(ClientKeyCode::Enter, 0));
    app.wait_line("日本語👩\u{200d}💻");
    app.input(press(ClientKeyCode::Char('c'), CONTROL));
    app.input(press(ClientKeyCode::Up, 0));
    app.input(press(ClientKeyCode::Backspace, 0));
    app.input(ClientPaneInputEvent::Paste("一\n二".into()));
    assert_eq!(
        rig.received(7),
        [
            at("p1", text("echo ")),
            at("p1", text("日本語👩\u{200d}💻")),
            at("p1", key("enter", KeyPhase::Down)),
            at("p1", key("ctrl-c", KeyPhase::Down)),
            at("p1", key("up", KeyPhase::Down)),
            at("p1", key("backspace", KeyPhase::Down)),
            at("p1", Received::Paste("一\n二".into())),
        ]
    );
}

#[test]
fn the_official_document_names_both_terminals_and_takes_versioned_writes() {
    let rig = Rig::start();
    let core = dial();
    let mut events = core.core().subscribe().unwrap_or_else(|e| panic!("{e}"));
    let live = |core: &CoreBackend| {
        let list = core.terminals().unwrap_or_else(|e| panic!("{e}"));
        let ids = list.iter().map(|info| info.id.as_str().to_owned());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(live(&core), ["p1", "p2"]);
    let doc = core
        .core()
        .doc_get("herdr-app")
        .unwrap_or_else(|e| panic!("{e}"));
    let tabs = doc.value["spaces"][0]["tabs"].as_array().map(Vec::len);
    assert_eq!((tabs, doc.version), (Some(2), 1));
    assert_eq!(
        core.core().doc_get("none").ok().map(|doc| doc.version),
        Some(0)
    );
    let mut value = doc.value.clone();
    value["spaces"][0]["name"] = json!("改名");
    let set = |version| core.core().doc_set("herdr-app", &value, version);
    assert_eq!(set(1).ok(), Some(2));
    let stale = set(1);
    assert!(
        matches!(&stale, Err(Error::Refused { kind: Some(kind), .. }) if kind == "conflict"),
        "{stale:?}"
    );
    let notices = events.next(LIMIT).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        matches!(
            &notices[..],
            [sheprd_core_client::event::Notice::Doc { version: 2, .. }]
        ),
        "{notices:?}"
    );
    // Lists and reads repeat by themselves and stay out of the record.
    let all = rig.events();
    assert_eq!(
        requests(&all, "h2"),
        [
            ("attach", ""),
            ("doc.set", "herdr-app"),
            ("doc.set", "herdr-app")
        ]
    );
}

#[test]
fn terminals_open_resize_detach_and_end_as_the_app_asks() {
    let rig = Rig::start();
    let core = dial();
    let mut labels = BTreeMap::new();
    labels.insert("herdr.space".to_owned(), "sp1".to_owned());
    let spawn = Spawn {
        labels: labels.clone(),
        ..Spawn::default()
    };
    let info = core.spawn(&spawn).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((info.id.as_str(), info.labels), ("p3", labels));
    let mut app = Viewer::attach(&core, "p3", 80, 24);
    app.run("printf '0123456789012345678901234567890123456789\\n'");
    app.wait_line("0123456789012345678901234567890123456789");
    let narrow = Size::new(20, 10).unwrap_or_else(|e| panic!("{e}"));
    app.terminal
        .resize(narrow)
        .unwrap_or_else(|e| panic!("{e}"));
    app.run("echo narrow");
    app.wait_line("narrow");
    app.terminal.focus(true).unwrap_or_else(|e| panic!("{e}"));
    drop(app);
    rig.wait("the detach", |events| {
        requests(events, "h2").contains(&("terminal.detach", "p3"))
    });
    // A viewer that comes back sees the screen at its own size.
    let mut app = Viewer::attach(&core, "p3", 40, 12);
    app.wait_line("0123456789012345678901234567890123456789");
    core.kill(&info.id).unwrap_or_else(|e| panic!("{e}"));
    app.wait("the end", |viewer| viewer.ended);
    let again = core.attach(&info.id, narrow, Role::Active);
    let kind = match again.err() {
        Some(Error::Refused { kind, .. }) => kind,
        other => panic!("{other:?}"),
    };
    assert_eq!(kind.as_deref(), Some("finished"));
    let recorded = rig.events();
    let asked = requests(&recorded, "h2");
    assert_eq!(
        asked[..5],
        [
            ("attach", ""),
            ("terminal.run", ""),
            ("terminal.attach", "p3"),
            ("terminal.resize", "p3 20x10"),
            ("terminal.focus", "p3"),
        ]
    );
    assert!(asked.contains(&("terminal.kill", "p3")));
}

#[test]
fn a_paint_brings_the_history_and_a_program_in_the_middle() {
    let _rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 60, 10);
    app.run("flood 300");
    app.wait_line("00000300 続けて出力しています flood");
    app.run("cat");
    app.input(commit("かな"));
    app.wait_line("かな");
    let mut other = Viewer::attach(&core, "p1", 60, 10);
    other.wait_line("かな");
    assert_eq!(other.lines(), app.lines());
    assert!(other.history >= 290, "{}", other.history);
    // Both viewers get what comes now.
    other.input(commit("漢字"));
    other.wait_line("かな漢字");
    app.wait_line("かな漢字");
}

#[test]
fn a_program_that_wants_every_key_gets_repeats_and_releases() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.run("keys");
    app.wait("report-all", |viewer| {
        viewer.keys.every_key && viewer.keys.releases
    });
    for kind in [
        ClientKeyKind::Press,
        ClientKeyKind::Repeat,
        ClientKeyKind::Release,
    ] {
        app.input(phase(ClientKeyCode::Up, 0, kind));
    }
    app.input(phase(
        ClientKeyCode::Char('c'),
        CONTROL,
        ClientKeyKind::Release,
    ));
    app.wait_line("release ctrl-c");
    app.input(commit("q"));
    app.wait("the end of keys", |viewer| !viewer.keys.every_key);
    let got = rig.received(7);
    assert_eq!(
        got[2..],
        [
            at("p1", key("up", KeyPhase::Down)),
            at("p1", key("up", KeyPhase::Repeat)),
            at("p1", key("up", KeyPhase::Up)),
            at("p1", key("ctrl-c", KeyPhase::Up)),
            at("p1", text("q")),
        ]
    );
}

#[test]
fn an_image_is_recorded_by_its_pixels_and_stored() {
    let rig = Rig::start();
    let core = dial();
    let _app = Viewer::attach(&core, "p2", 80, 24);
    let image = png(64, 48);
    let put = core.core().put("p2", "paste.png", &image);
    let put = put.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((put.path.as_str(), put.bytes), (IMAGE_PATH, image.len()));
    let expected = Received::Image {
        bytes: image.len() as u64,
        width: 64,
        height: 48,
    };
    assert_eq!(rig.received(1), [at("p2", expected)]);
}

#[test]
fn a_dropped_core_is_away_until_it_is_restored() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.input(commit("before"));
    app.wait_line("h2/p1 $ before");
    rig.act(r#"{"do":"drop","host":"h2"}"#);
    app.wait("the loss", |viewer| viewer.lost);
    assert!(app.terminal.input(&commit("gone")).is_err() || core.core().is_lost());
    let refused = super::super::dial_herdr2("h2", "default");
    assert!(refused.is_err_and(|error| error.to_string().contains("h2")));
    rig.act(r#"{"do":"restore","host":"h2"}"#);
    rig.wait_did("h2", "restore");
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.input(commit("+after"));
    app.wait_line("h2/p1 $ before+after");
    assert_eq!(rig.received(2).len(), 2);
}

/// Text can still be on its way when the host breaks the link. It was typed
/// into `p1`, so it shows as that and not as another place's input, and the
/// shell that comes next does not get it.
#[test]
fn what_a_broken_link_still_brings_keeps_its_terminals_name() {
    let _turn = turn();
    let tape = Tape::start();
    let mut core = Herdr2::new("h2", Shared::default());
    let (_app, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
    let link = Link::new(1, end).unwrap_or_else(|e| panic!("{e}"));
    assert!(core.dialed(link).is_some());
    core.message(1, Mail::Hello(b"{\"id\":0}".to_vec()));
    let send = |core: &mut Herdr2, channel, payload: &[u8]| {
        let (kind, payload) = (Kind::Data, payload.to_vec());
        core.message(
            1,
            Mail::Frame {
                channel,
                kind,
                payload,
            },
        );
        core.tick(Instant::now());
    };
    let call = |method: &str, params: Value| {
        json!({"id": 1, "method": method, "params": params}).to_string()
    };
    let attach = call(
        "terminal.attach",
        json!({"terminal": "p1", "cols": 80, "rows": 24}),
    );
    send(&mut core, 0, attach.as_bytes());
    send(&mut core, 1, b"before");
    core.act(&Act::Restart { host: "h2".into() });
    send(&mut core, 1, b"late\x1b[200~cut");
    let kill = call("terminal.kill", json!({"terminal": "p1"}));
    send(&mut core, 0, kill.as_bytes());
    core.gone(1);
    assert!(core.seats.is_empty());
    let p1 = core.live("p1").map(|terminal| terminal.pane.screen.text());
    let shown = p1.unwrap_or_else(|e| panic!("p1 was killed: {e}"));
    assert!(!shown.concat().contains("late"), "{shown:?}");
    let events: Vec<Event> = tape.take().into_iter().map(|(_, event)| event).collect();
    assert_eq!(
        inputs(&events),
        [
            at("p1", text("before")),
            at("p1", text("late")),
            at("p1", chord::raw(b"\x1b[200~cut")),
        ]
    );
    assert_eq!(
        requests(&events, "h2"),
        [
            ("attach", ""),
            ("terminal.attach", "p1"),
            ("terminal.kill", "p1")
        ]
    );
}

#[test]
fn a_restart_gives_every_terminal_a_fresh_shell() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.run("cat");
    let first = core.core().hello().core.id.clone();
    rig.act(r#"{"do":"restart","host":"h2"}"#);
    app.wait("the end", |viewer| viewer.lost);
    let core = dial();
    assert_eq!(core.core().hello().core.id, first, "the same core");
    let app = Viewer::attach(&core, "p1", 80, 24);
    assert!(app.lines().contains(&"h2/p1 $".to_owned()));
    assert!(!app.lines().concat().contains("cat"));
}

#[test]
fn an_incompatible_core_is_refused_by_the_client() {
    let rig = Rig::start();
    let core = dial();
    rig.act(r#"{"do":"incompatible","host":"h2","on":true}"#);
    rig.wait_did("h2", "incompatible");
    let error = super::super::dial_herdr2("h2", "default").err();
    let error = error.map(|error| error.to_string()).unwrap_or_default();
    assert!(error.contains("generation 2"), "{error}");
    let deadline = Instant::now() + LIMIT;
    while !core.core().is_lost() {
        assert!(Instant::now() < deadline, "the old connection goes on");
        std::thread::sleep(Duration::from_millis(2));
    }
    rig.act(r#"{"do":"incompatible","host":"h2","on":false}"#);
    rig.wait_did("h2", "incompatible off");
    dial();
}

#[test]
fn a_delayed_answer_holds_neither_input_nor_lists() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    rig.act(r#"{"do":"delay","host":"h2","ms":400}"#);
    rig.wait_did("h2", "delay 400");
    let begun = Instant::now();
    let running = std::thread::scope(|scope| {
        let run = scope.spawn(|| core.spawn(&Spawn::default()).map(|_| begun.elapsed()));
        rig.wait("the request", |events| {
            requests(events, "h2").last() == Some(&("terminal.run", ""))
        });
        app.input(commit("meanwhile"));
        app.wait_line("h2/p1 $ meanwhile");
        let listed = core.terminals().map(|list| list.len());
        assert_eq!(listed.ok(), Some(2), "the terminal opens later");
        run.join()
    });
    let took = running
        .unwrap_or_else(|_| panic!("run"))
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(took >= Duration::from_millis(400), "{took:?}");
    assert_eq!(core.terminals().map(|list| list.len()).ok(), Some(3));
}

#[test]
fn a_refused_command_changes_nothing_and_attaching_is_never_refused() {
    let rig = Rig::start();
    let core = dial();
    rig.act(r#"{"do":"refuse","host":"h2"}"#);
    rig.wait_did("h2", "refuse");
    let _app = Viewer::attach(&core, "p1", 80, 24);
    let refused = core.spawn(&Spawn::default());
    assert!(
        matches!(&refused, Err(Error::Refused { kind: Some(kind), .. }) if kind == "refused"),
        "{refused:?}"
    );
    assert!(core.spawn(&Spawn::default()).is_ok());
    assert_eq!(
        hosts_acts(&rig.events(), "h2"),
        ["refuse", "refused terminal.run"]
    );
}

#[test]
fn sustained_output_arrives_whole_while_typing_goes_on() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.run("flood 6000");
    for _ in 0..50 {
        app.input(phase(ClientKeyCode::Up, 0, ClientKeyKind::Repeat));
    }
    app.wait_line("00006000 続けて出力しています flood");
    assert_eq!(rig.received(52).len(), 52);
    assert!(!core.core().is_lost());
}

/// A viewer that does not read gets no more than its credit, and the program
/// waits instead of filling the host's memory.
#[test]
fn output_stops_at_the_viewers_credit_and_goes_on_with_more() {
    let rig = Rig::start();
    let mut wire = Wire::dial(&rig);
    wire.attach("p1");
    wire.send(1, Kind::Data, b"flood 1000000\r");
    // Everything the host sends until it has been silent for a while.
    let read = |wire: &mut Wire| {
        let quiet = Some(Duration::from_millis(400));
        let set = wire.stream.set_read_timeout(quiet);
        set.unwrap_or_else(|e| panic!("{e}"));
        let mut total = 0;
        let mut header = [0; HEADER];
        while wire.stream.read_exact(&mut header).is_ok() {
            let length = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
            let mut payload = vec![0; length as usize];
            let got = wire.stream.read_exact(&mut payload);
            got.unwrap_or_else(|e| panic!("{e}"));
            if header[0] == 1 {
                total += payload.len();
            }
        }
        total
    };
    assert_eq!(read(&mut wire), CREDIT);
    wire.send(1, Kind::Credit, &1000_u32.to_le_bytes());
    assert_eq!(read(&mut wire), 1000);
    // Long enough to print more than the host may keep for a viewer. A slow
    // machine prints less, which proves less but fails nothing.
    std::thread::sleep(Duration::from_millis(2500));
    wire.send(1, Kind::Data, b"\x03");
    wire.send(1, Kind::Credit, &(64_u32 << 20).to_le_bytes());
    let kept = read(&mut wire);
    assert!(kept > 0 && kept < BEHIND + PIECE, "{kept}");
}

/// It takes the bytes, but never says that it used them.
#[test]
fn a_viewer_that_uses_nothing_loses_only_its_own_link() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    let mut wire = Wire::dial(&rig);
    wire.attach("p1");
    let reading = std::thread::spawn(move || io::copy(&mut wire.stream, &mut io::sink()));
    let text = "0123456789 ".repeat(100_000);
    for number in 1..=TOO_FAR / text.len() + 2 {
        let line = format!("{text}\nround {number}\n");
        let act = json!({"do": "print", "host": "h2", "text": line, "pane": "p1"});
        rig.act(&act.to_string());
        app.wait_line(&format!("round {number}"));
    }
    rig.wait_did("h2", "gave a viewer up");
    assert!(
        reading.join().is_ok_and(|read| read.is_ok()),
        "the link ended"
    );
    app.input(commit("still here"));
    app.wait_line("h2/p1 $ still here");
}

#[test]
fn a_program_that_exits_ends_its_terminal() {
    let rig = Rig::start();
    let core = dial();
    let mut app = Viewer::attach(&core, "p2", 80, 24);
    app.run("exit");
    app.wait("the end", |viewer| viewer.ended);
    let all = core.core().list(true).unwrap_or_else(|e| panic!("{e}"));
    let ended = all.terminals.iter().find(|t| t.address == "p2");
    assert_eq!(ended.and_then(|t| t.reason.as_deref()), Some("exited"));
    // An act that found no program must not look done.
    let p1 = TerminalId::new("p1").unwrap_or_else(|e| panic!("{e}"));
    core.kill(&p1).unwrap_or_else(|e| panic!("{e}"));
    rig.act(r#"{"do":"shell","host":"h2","line":"cat"}"#);
    rig.wait_did("h2", "failed shell cat");
    assert_eq!(hosts_acts(&rig.events(), "h2"), ["failed shell cat"]);
}

/// The app encodes a key for what the program asked. When it gets that wrong
/// a real program prints the bytes, so the record must not name the key.
#[test]
fn a_key_report_that_no_program_asked_for_is_raw() {
    let rig = Rig::start();
    let mut wire = Wire::dial(&rig);
    wire.attach("p1");
    let release = b"\x1b[99;5:3u";
    wire.send(1, Kind::Data, release);
    assert_eq!(rig.received(1), [at("p1", chord::raw(release))]);
    rig.act(r#"{"do":"report_keys","host":"h2","on":true}"#);
    rig.wait_did("h2", "report_keys");
    wire.send(1, Kind::Data, release);
    assert_eq!(rig.received(2)[1], at("p1", key("ctrl-c", KeyPhase::Up)));
}

/// The bare protocol, for what the client never sends.
struct Wire {
    stream: UnixStream,
}

impl Wire {
    fn dial(rig: &Rig) -> Self {
        let stream = rig.practice.dial("h2", super::super::HERDR2);
        let stream = stream.map(super::super::Dialed::wait);
        let mut stream = stream.unwrap_or_else(|e| panic!("{e}"));
        let hello = b"{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"hello\",\"params\":{}}\n";
        stream.write_all(hello).unwrap_or_else(|e| panic!("{e}"));
        let mut answer = [0];
        while answer != *b"\n" {
            let read = stream.read_exact(&mut answer);
            read.unwrap_or_else(|e| panic!("{e}"));
        }
        Self { stream }
    }

    fn send(&mut self, channel: u32, kind: Kind, payload: &[u8]) {
        let frame = encode(channel, kind, payload).unwrap_or_else(|e| panic!("{e}"));
        let sent = self.stream.write_all(&frame);
        sent.unwrap_or_else(|e| panic!("{e}"));
    }

    /// Attaches to `terminal`; the first one gets channel 1.
    fn attach(&mut self, terminal: &str) {
        let params = json!({"terminal": terminal, "cols": 80, "rows": 24});
        let request = json!({"id": 1, "method": "terminal.attach", "params": params});
        self.send(0, Kind::Data, request.to_string().as_bytes());
    }
}

/// Input for a terminal that ended, that was detached, that never was, and
/// bytes that are no frame: all of it leaves a mark.
#[test]
fn nothing_that_arrives_is_left_unrecorded() {
    let rig = Rig::start();
    let mut app = Wire::dial(&rig);
    app.attach("p1");
    app.send(1, Kind::Data, b"\x1b[200~cut off");
    app.send(1, Kind::Close, b"");
    app.send(1, Kind::Data, b"after the detach");
    app.send(7, Kind::Data, b"no channel\x1b[200~x");
    app.send(0, Kind::Data, b"no json");
    let wire = |bytes: &[u8]| at("wire", chord::raw(bytes));
    assert_eq!(
        rig.received(5),
        [
            at("p1", chord::raw(b"\x1b[200~cut off")),
            at("p1", text("after the detach")),
            at("channel-7", text("no channel")),
            at("channel-7", chord::raw(b"\x1b[200~x")),
            wire(b"no json"),
        ]
    );
    let bad_kind = b"\x01\0\0\0\x09\0\0\0\0";
    let too_long = b"\x01\0\0\0\0\xff\xff\xff\xff";
    let mut count = 5;
    // Control frames the protocol does not have.
    for (channel, kind, payload) in [
        (0, Kind::Credit, &b"abc"[..]),
        (1, Kind::Resize, b"ab"),
        (1, Kind::Focus, b"\x02x"),
        (9, Kind::Resize, b"abcd"),
    ] {
        let mut app = Wire::dial(&rig);
        app.attach("p1");
        app.send(channel, kind, payload);
        count += 1;
        assert_eq!(rig.received(count).last(), Some(&wire(payload)));
    }
    for junk in [bad_kind, too_long] {
        count += 1;
        let mut stream = Wire::dial(&rig).stream;
        stream.write_all(junk).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(rig.received(count).last(), Some(&wire(junk)));
        assert_eq!(stream.read(&mut [0; 1]).ok(), Some(0), "still connected");
    }
    // A program that reads the mouse gets its reports; they are no text.
    rig.act("{\"do\":\"print\",\"host\":\"h2\",\"text\":\"\\u001b[?1000h\\u001b[?1006h\"}");
    let core = super::super::dial_herdr2("h2", "default").unwrap_or_else(|e| panic!("{e}"));
    let mut app = Viewer::attach(&core, "p1", 80, 24);
    app.input(ClientPaneInputEvent::Mouse {
        kind: ClientMouseKind::ScrollUp,
        position: ClientMousePosition::Cell { column: 3, row: 4 },
        geometry: None,
        modifiers: 0,
        lines: 1,
    });
    let last = rig.received(count + 1).pop();
    assert_eq!(last, Some(at("p1", chord::raw(b"\x1b[<64;4;5M"))));
    let events = rig.events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Event::Lost { .. }))
    );
    assert_eq!(inputs(&events).len(), count + 1);
}
