//! Addresses, acts and lifetimes, and the rig the daemon tests share: running
//! hosts with a tape, and the production clients dialed into them.
use super::*;
use crate::{
    device_check::tap::{Tape, tests::turn},
    live::Live,
};
use sheprd_client::protocol::{
    ClientKeyCode, ClientKeyKind, ClientPaneInputEvent, ClientSurfaceSize, FrameData,
    PaneSurfacePane,
};
use std::{cell::RefCell, sync::MutexGuard, time::Instant};
use yebisu_check::event::{Event, KeyPhase, Received};

/// Longer than anything here takes, shorter than a stuck test may last.
const LIMIT: Duration = Duration::from_secs(20);

pub(in crate::device_check) struct Rig {
    pub(in crate::device_check) practice: Practice,
    tape: Tape,
    seen: RefCell<Vec<Event>>,
    turn: MutexGuard<'static, ()>,
}

impl Rig {
    pub(in crate::device_check) fn start() -> Self {
        let turn = turn();
        let tape = Tape::start();
        Self {
            practice: Practice::start(),
            tape,
            seen: RefCell::default(),
            turn,
        }
    }

    /// Ends the hosts and the tape; no other test records before the turn ends.
    fn end(self) -> MutexGuard<'static, ()> {
        drop(self.practice);
        self.turn
    }

    /// Does an act written as a catalog writes it.
    #[track_caller]
    pub(in crate::device_check) fn act(&self, act: &str) {
        let parsed: Act = serde_json::from_str(act).unwrap_or_else(|e| panic!("{act}: {e}"));
        let done = self.practice.act(&parsed);
        assert!(done.unwrap_or_else(|e| panic!("{act}: {e}")), "{act}");
    }

    pub(in crate::device_check) fn events(&self) -> Vec<Event> {
        let new = self.tape.take().into_iter().map(|(_, event)| event);
        let new: Vec<Event> = new.collect();
        new.iter().for_each(in_vocabulary);
        self.seen.borrow_mut().extend(new);
        self.seen.borrow().clone()
    }

    /// Waits until the record satisfies `done` and returns it.
    #[track_caller]
    pub(in crate::device_check) fn wait(
        &self,
        what: &str,
        done: impl Fn(&[Event]) -> bool,
    ) -> Vec<Event> {
        let deadline = Instant::now() + LIMIT;
        loop {
            let events = self.events();
            if done(&events) {
                return events;
            }
            assert!(Instant::now() < deadline, "{what}: {events:#?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[track_caller]
    pub(super) fn wait_did(&self, host: &str, did: &str) {
        self.wait(did, |events| hosts_record(events, host).contains(&did));
    }

    /// Waits for `count` inputs and returns all there are, as `at` and what.
    #[track_caller]
    pub(super) fn received(&self, count: usize) -> Vec<(String, Received)> {
        inputs(&self.wait("input", |events| inputs(events).len() >= count))
    }
}

impl Rig {
    /// Waits for `count` inputs and returns the record.
    #[track_caller]
    pub(super) fn received_events(&self, count: usize) -> Vec<Event> {
        self.wait("input", |events| inputs(events).len() >= count)
    }
}

/// What a host records of itself and of the app. `catalog_tests` refuses a claim
/// about anything else: it would never be seen, or "never" be true of every app.
pub(in crate::device_check) struct Vocabulary {
    pub(in crate::device_check) requests: &'static [&'static str],
    pub(in crate::device_check) arguments: &'static [&'static str],
    /// The first words of what it does, besides `answered` and `refused`.
    pub(in crate::device_check) does: &'static [&'static str],
    /// Input has the bytes it came as.
    pub(in crate::device_check) bytes: bool,
}

const OF_HERDR1: Vocabulary = Vocabulary {
    requests: &[
        // keep-sorted start
        "attach",
        "blur",
        "client_shell.surface.set",
        "detach",
        "focus",
        "pane.close",
        "pane.copy_search",
        "pane.focus",
        "pane.focus_direction",
        "pane.link.resolve",
        "pane.rename",
        "pane.resize",
        "pane.scroll",
        "pane.split",
        "pane.swap",
        "pane.wheel",
        "pane.zoom",
        "resize",
        "tab.close",
        "tab.create",
        "tab.focus",
        "tab.move",
        "tab.rename",
        "workspace.close",
        "workspace.create",
        "workspace.focus",
        "workspace.rename",
        // keep-sorted end
    ],
    arguments: &[
        // keep-sorted start
        "columns",
        "direction",
        "label",
        "lines",
        "link",
        "mode",
        "offset",
        "query",
        "rows",
        // keep-sorted end
    ],
    does: &[
        // keep-sorted start
        "agent",
        "arrange",
        "block",
        "delay",
        "drop",
        "failed",
        "fault",
        "focus_pane",
        "incompatible",
        "indent",
        "let_go",
        "notified",
        "open",
        "popup",
        "print",
        "refuse",
        "report_keys",
        "restart",
        "restore",
        "sent",
        "shell",
        "withheld",
        // keep-sorted end
    ],
    bytes: false,
};

const OF_HERDR2: Vocabulary = Vocabulary {
    requests: &[
        // keep-sorted start
        "attach",
        "detach",
        "doc.set",
        "terminal.attach",
        "terminal.blur",
        "terminal.detach",
        "terminal.facts",
        "terminal.focus",
        "terminal.kill",
        "terminal.resize",
        "terminal.run",
        // keep-sorted end
    ],
    arguments: &["columns", "history", "link", "rows"],
    does: &[
        // keep-sorted start
        "agent",
        "arrange",
        "block",
        "delay",
        "drop",
        "failed",
        "fault",
        "gave",
        "incompatible",
        "indent",
        "let_go",
        "open",
        "print",
        "refuse",
        "report_keys",
        "restart",
        "restore",
        "shell",
        // keep-sorted end
    ],
    bytes: true,
};

pub(in crate::device_check) fn vocabulary(host: &str) -> Option<&'static Vocabulary> {
    if HERDR1.contains(&host) {
        Some(&OF_HERDR1)
    } else if HERDR2.contains(&host) {
        Some(&OF_HERDR2)
    } else {
        None
    }
}

/// The panes of a host that `act` arranges, or those of its start.
pub(in crate::device_check) fn panes(act: &Act) -> Vec<String> {
    match Plan::of(act) {
        Some(Ok(plan)) => {
            let panes = plan.greetings("").into_iter();
            panes.map(|(pane, _)| pane).collect()
        }
        _ => ["p1", "p2"].map(str::to_owned).to_vec(),
    }
}

/// Every test of a host keeps the vocabulary whole.
#[track_caller]
fn in_vocabulary(event: &Event) {
    let (host, known) = match event {
        Event::Request {
            host, method, args, ..
        } => (host, {
            // The names of messages that the app never sends.
            let foreign = method.starts_with(char::is_uppercase) || method.starts_with("endpoint.");
            vocabulary(host).is_none_or(|all| {
                foreign
                    || all.requests.contains(&method.as_str())
                        && args
                            .keys()
                            .all(|name| all.arguments.contains(&name.as_str()))
            })
        }),
        Event::Host { host, did, .. } => (host, {
            let first = did.split(' ').next().unwrap_or_default();
            let answer = ["answered", "refused"].contains(&first);
            vocabulary(host).is_none_or(|all| answer || all.does.contains(&first))
        }),
        _ => return,
    };
    assert!(known, "{host} has no {event:?} in its vocabulary");
}

pub(in crate::device_check) fn inputs(events: &[Event]) -> Vec<(String, Received)> {
    let received = events.iter().filter_map(|event| match event {
        Event::Received { at, what, .. } => Some((at.to_string(), what.clone())),
        _ => None,
    });
    received.collect()
}

pub(in crate::device_check) fn requests<'a>(
    events: &'a [Event],
    from: &str,
) -> Vec<(&'a str, &'a str)> {
    let requests = events.iter().filter_map(|event| match event {
        Event::Request {
            host,
            method,
            target,
            ..
        } if host == from => Some((method.as_str(), target.as_deref().unwrap_or_default())),
        _ => None,
    });
    requests.collect()
}

/// What the session had a host do, and what the host could not or would not do.
/// Its ordinary answers are in [`hosts_record`].
pub(super) fn hosts_acts<'a>(events: &'a [Event], from: &str) -> Vec<&'a str> {
    let mut acts = hosts_record(events, from);
    acts.retain(|did| *did != "sent snapshot" && !did.starts_with("answered "));
    acts
}

pub(super) fn hosts_record<'a>(events: &'a [Event], from: &str) -> Vec<&'a str> {
    let acts = events.iter().filter_map(|event| match event {
        Event::Host { host, did, .. } if host == from => Some(did.as_str()),
        _ => None,
    });
    acts.collect()
}

pub(super) fn text(text: &str) -> Received {
    Received::Text(text.to_owned())
}
pub(super) fn key(chord: &str, phase: KeyPhase) -> Received {
    Received::Key {
        chord: chord.to_owned(),
        phase,
    }
}

pub(super) fn press(code: ClientKeyCode, modifiers: u8) -> ClientPaneInputEvent {
    phase(code, modifiers, ClientKeyKind::Press)
}
pub(super) fn phase(
    code: ClientKeyCode,
    modifiers: u8,
    kind: ClientKeyKind,
) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code,
        modifiers,
        kind,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    }
}
pub(super) fn commit(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::TextCommit(text.to_owned())
}

/// A PNG of this size.
pub(super) fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(width, height)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap_or_else(|e| panic!("{e}"));
    bytes.into_inner()
}

/// The text of a frame's rows within `area`, blanks trimmed.
pub(super) fn rows(frame: &FrameData, area: (u16, u16, u16, u16)) -> Vec<String> {
    let (x, y, width, height) = area;
    (y..y + height)
        .map(|row| {
            let start = usize::from(row) * usize::from(frame.width) + usize::from(x);
            let cells = &frame.cells[start..start + usize::from(width)];
            let mut text = String::new();
            for (index, cell) in cells.iter().enumerate() {
                // The second cell of a wide character is no blank.
                let wide = index > 0 && {
                    let before = &cells[index - 1].symbol;
                    unicode_width::UnicodeWidthStr::width(before.as_str()) == 2
                };
                if !wide {
                    text.push_str(&cell.symbol);
                }
            }
            text.trim_end().to_owned()
        })
        .collect()
}

/// The production Herdr 1 client with the app's reducer behind it.
pub(super) struct Viewer {
    pub(super) client: sheprd_client::Client,
    pub(super) live: Live,
    pub(super) boot: String,
}

impl Viewer {
    #[track_caller]
    pub(super) fn dial(host: &str) -> Self {
        let client = dial_herdr1(host).unwrap_or_else(|e| panic!("{host}: {e}"));
        let mut viewer = Self {
            client,
            live: Live::default(),
            boot: String::new(),
        };
        viewer.wait("the first frame", |live| live.surface.is_some());
        viewer.boot = viewer.live.boot.clone().unwrap_or_default();
        viewer
    }

    #[track_caller]
    pub(super) fn wait(&mut self, what: &str, done: impl Fn(&Live) -> bool) {
        let deadline = Instant::now() + LIMIT;
        while !done(&self.live) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.client.events.recv_timeout(left) {
                Ok(event) => self.live.apply(event),
                Err(error) => panic!("{what}: {error}, {:?}", self.lines()),
            }
        }
    }

    #[track_caller]
    pub(super) fn wait_line(&mut self, line: &str) {
        self.wait(line, |live| {
            let frame = live.surface.as_ref().map(|surface| &surface.frame);
            frame.is_some_and(|f| all_rows(f).iter().any(|row| row.trim_end() == line))
        });
    }

    /// Waits until the block `name` is drawn at `spot`.
    #[track_caller]
    pub(super) fn wait_block(&mut self, spot: &yebisu_check::event::Spot, name: &str) {
        let text = shell::print::block(name).unwrap_or_default();
        let wanted: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        self.wait(name, |live| {
            let Some(frame) = live.surface.as_ref().map(|surface| &surface.frame) else {
                return false;
            };
            let Some(height) = frame.height.checked_sub(spot.row) else {
                return false;
            };
            if spot.column + spot.columns > frame.width {
                return false;
            }
            let rows = rows(frame, (spot.column, spot.row, spot.columns, height));
            let shown: String = rows.concat();
            let shown: String = shown.chars().filter(|c| !c.is_whitespace()).collect();
            shown.starts_with(&wanted)
        });
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let surface = self.live.surface.as_ref();
        surface.map_or_else(Vec::new, |surface| all_rows(&surface.frame))
    }

    pub(super) fn panes(&self) -> Vec<PaneSurfacePane> {
        let surface = self.live.surface.as_ref();
        surface.map_or_else(Vec::new, |surface| surface.panes.clone())
    }

    #[track_caller]
    pub(super) fn input(&self, pane: &str, event: ClientPaneInputEvent) {
        let sent = self.client.handle.send_input(&self.boot, pane, [event]);
        sent.unwrap_or_else(|e| panic!("{pane}: {e}"));
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) {
        let options = sheprd_client::ConnectOptions {
            surface_size: ClientSurfaceSize { cols, rows },
            cell_width_px: 8,
            cell_height_px: 16,
        };
        let sent = self.client.handle.resize(&self.boot, options);
        sent.unwrap_or_else(|e| panic!("resize: {e}"));
    }

    /// Types `line` and Return.
    pub(super) fn run(&self, pane: &str, line: &str) {
        self.input(pane, commit(line));
        self.input(pane, press(ClientKeyCode::Enter, 0));
    }

    /// Sends a request and waits for its answer.
    #[track_caller]
    pub(super) fn request(
        &mut self,
        method: sheprd_client::Method,
        params: serde_json::Value,
    ) -> serde_json::Value {
        let sent = self.client.handle.request(&self.boot, method, params);
        let id = sent.unwrap_or_else(|e| panic!("{method}: {e}"));
        let deadline = Instant::now() + LIMIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self.client.events.recv_timeout(left);
            let event = event.unwrap_or_else(|e| panic!("{method}: {e}"));
            let answer = match &event {
                sheprd_client::ClientEvent::Response {
                    request_id,
                    response,
                } if *request_id == id => Some(response.clone()),
                sheprd_client::ClientEvent::CommandRejected { reason, .. } => {
                    panic!("{method}: {reason}")
                }
                _ => None,
            };
            self.live.apply(event);
            if let Some(answer) = answer {
                return answer;
            }
        }
    }
}

fn all_rows(frame: &FrameData) -> Vec<String> {
    rows(frame, (0, 0, frame.width, frame.height))
}

#[test]
fn only_the_reserved_domain_is_a_practice_host() {
    assert_eq!(address("h1"), "h1@practice.invalid");
    assert_eq!(name(&address("h2b")), Some("h2b"));
    for real in ["h1", "me@example.com", "h1@practice.invalid.example.com"] {
        assert_eq!(name(real), None);
    }
}

#[test]
fn an_act_of_the_app_is_left_to_it_and_a_wrong_one_is_an_error() {
    let rig = Rig::start();
    let act = |text: &str| {
        let act: Act = serde_json::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        rig.practice.act(&act).map_err(|error| error.to_string())
    };
    for own in [
        r#"{"do":"open","host":"h1"}"#,
        r#"{"do":"set","option":"density","value":"compact"}"#,
        r#"{"do":"copy_text","text":"x"}"#,
        r#"{"do":"copy_image","width":4,"height":4}"#,
        r#"{"do":"auto","name":"x"}"#,
    ] {
        assert_eq!(act(own), Ok(false), "{own}");
    }
    assert_eq!(act(r#"{"do":"drop","host":"h1b"}"#), Ok(true));
    for wrong in [
        r#"{"do":"drop","host":"h3"}"#,
        r#"{"do":"popup","host":"h2","show":true}"#,
        r#"{"do":"focus_pane","host":"h2","pane":"p2"}"#,
    ] {
        assert!(act(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_dial_needs_running_hosts_of_that_herdr() {
    let rig = Rig::start();
    assert!(dial_herdr1("h2").is_err() && dial_herdr1("h9").is_err());
    assert!(dial_herdr2("h1", "default").is_err());
    assert!(dial_herdr2("h2", "space-1").is_err());
    let _turn = rig.end();
    let error = dial_herdr1("h1").err().map(|error| error.to_string());
    assert_eq!(error, Some(Error::NotRunning.to_string()));
}

/// The app accepts a photo of 48 million pixels, so it is an image here too.
#[test]
fn a_photo_counts_as_an_image() {
    let photo = png(8064, 6048);
    let bytes = photo.len() as u64;
    let seen = orders::image(&photo);
    let (width, height) = (8064, 6048);
    assert_eq!(
        seen,
        Received::Image {
            bytes,
            width,
            height
        }
    );
}

/// The hosts end with the last clone, and every connection and thread with
/// them, though the app still holds its ends.
#[test]
fn dropping_the_practice_ends_its_connections_and_threads() {
    let rig = Rig::start();
    let mut one = Viewer::dial("h1");
    let two = dial_herdr2("h2", "default").unwrap_or_else(|e| panic!("{e}"));
    // A program that never rests must not keep its host.
    one.run("p1", "flood 100000000");
    let clone = rig.practice.clone();
    let _turn = rig.end();
    assert!(dial_herdr1("h1b").is_ok(), "a clone still runs the hosts");
    std::thread::scope(|scope| {
        scope.spawn(|| drop(clone));
        one.wait("the end", |live| !live.connected && live.boot.is_some());
    });
    let deadline = Instant::now() + LIMIT;
    while !two.core().is_lost() {
        assert!(Instant::now() < deadline, "Herdr 2 stays connected");
        std::thread::sleep(Duration::from_millis(2));
    }
    #[cfg(target_os = "linux")]
    loop {
        let tasks = std::fs::read_dir("/proc/self/task").unwrap_or_else(|e| panic!("{e}"));
        let left: Vec<String> = tasks
            .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
            .filter(|name| name.starts_with("practice-"))
            .collect();
        if left.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "still running: {left:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// With nothing to do a host sleeps: no thread of it uses the processor.
#[cfg(target_os = "linux")]
#[test]
fn an_idle_host_does_not_spin() {
    let rig = Rig::start();
    let _one = Viewer::dial("h1");
    let ticks = || -> u64 {
        let tasks = std::fs::read_dir("/proc/self/task").unwrap_or_else(|e| panic!("{e}"));
        tasks
            .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("stat")).ok())
            .filter(|stat| stat.contains("(practice-"))
            .filter_map(|stat| {
                let fields = stat.rsplit(')').next()?.split_whitespace();
                let used: Vec<u64> = fields
                    .skip(11)
                    .take(2)
                    .filter_map(|n| n.parse().ok())
                    .collect();
                Some(used.iter().sum::<u64>())
            })
            .sum()
    };
    std::thread::sleep(Duration::from_millis(100));
    let before = ticks();
    std::thread::sleep(Duration::from_millis(600));
    // A spinning thread would use about 60 ticks of 10 ms.
    assert!(ticks() - before <= 3, "{} ticks", ticks() - before);
    drop(rig);
}

/// A dial that is held back belongs to its gesture. The app's own dial thread
/// waits for it, so without an end it would connect in the middle of a later
/// one, or keep the hosts and the port of their pages after the session.
#[test]
fn a_slow_dial_ends_with_its_gesture_and_with_the_session() {
    let rig = Rig::start();
    let hosts = ["h1", "h2"];
    let slow = || {
        for host in hosts {
            rig.act(&format!(
                r#"{{"do":"fault","host":"{host}","kind":{{"slow_dial":60000}}}}"#
            ));
        }
        let before = rig.events().len();
        let dials = hosts.map(|host| {
            let (done, dialed) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let one = Practice::connect(host, if host == "h1" { HERDR1 } else { HERDR2 });
                let _ = done.send(one.is_ok());
            });
            dialed
        });
        for host in hosts {
            rig.wait("the slow dial", |events| {
                hosts_record(&events[before..], host).contains(&"fault slow_dial")
            });
        }
        dials
    };
    let dials = slow();
    for host in hosts {
        let open = Act::Open {
            host: host.into(),
            prefix: None,
            away: false,
        };
        assert!(rig.practice.act(&open).is_ok());
    }
    for dialed in dials {
        assert_eq!(dialed.recv_timeout(LIMIT), Ok(true), "it goes on at once");
    }
    let dials = slow();
    let _turn = rig.end();
    let deadline = Instant::now() + LIMIT;
    while Practice::running().is_ok() {
        assert!(Instant::now() < deadline, "a dial keeps the hosts");
        std::thread::sleep(Duration::from_millis(2));
    }
    for dialed in dials {
        assert!(dialed.recv_timeout(LIMIT).is_ok());
    }
}

/// A cue lets a dial go that would be held for a minute, and the ones after it are
/// not held either.
#[test]
fn a_dial_that_is_held_back_goes_on_with_a_cue() {
    let rig = Rig::start();
    for (host, kind) in [("h1", HERDR1), ("h2", HERDR2)] {
        rig.act(&format!(
            r#"{{"do":"fault","host":"{host}","kind":{{"slow_dial":60000}}}}"#
        ));
        let dial = || {
            let (done, dialed) = std::sync::mpsc::channel();
            let host = host.to_owned();
            std::thread::spawn(move || {
                let _ = done.send(Practice::connect(&host, kind).is_ok());
            });
            dialed
        };
        let held = dial();
        rig.wait_did(host, "fault slow_dial");
        assert!(held.try_recv().is_err(), "{host}");
        rig.act(&format!(r#"{{"do":"let_go","host":"{host}"}}"#));
        assert_eq!(held.recv_timeout(LIMIT), Ok(true), "{host}");
        assert_eq!(dial().recv_timeout(LIMIT), Ok(true), "{host}");
        let held = rig.events();
        let held = hosts_record(&held, host).into_iter();
        assert_eq!(held.filter(|did| *did == "fault slow_dial").count(), 1);
    }
}
