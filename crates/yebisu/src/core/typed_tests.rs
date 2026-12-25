//! Input through the real worker: it reaches the terminal it names, focused
//! or not, once and in order, or is counted as refused.
use super::{Command, Session};
use crate::{
    core_mock::{paste::Probe, transport::Control},
    input_target::Target,
    live::{CoreLive, Live},
    shell::single_pane::Mailbox,
    terminal::InputTarget,
};
use sheprd_backend::{ClientPaneInputEvent, Size};
use std::{
    sync::{Arc, Mutex, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};
use yebisu_input::Why;

const G: u64 = 40;
const BOUND: Duration = Duration::from_secs(30);

struct Rig {
    session: Option<Session>,
    inbox: Arc<Mutex<Live>>,
    probe: Probe,
    control: Control,
}

impl Rig {
    /// A connected session with the one terminal `t1`, painted.
    fn start() -> Self {
        let (probe, control) = (Probe::default(), Control::default());
        // No terminal of its own, so the session starts `t1`, then `t2`.
        let host = crate::core_mock::Host::default();
        host.set_live(&[]);
        let (backend, _receipts) = host
            .controlled(probe.clone(), control.clone())
            .unwrap_or_else(|e| panic!("mock: {e}"));
        let inbox = Arc::new(Mutex::new(Live::default()));
        let session = Session::start(
            "typed".into(),
            G,
            inbox.clone(),
            move || Ok(backend),
            None,
            Mailbox::detached(),
        )
        .unwrap_or_else(|e| panic!("start: {e}"));
        let rig = Self {
            session: Some(session),
            inbox,
            probe,
            control,
        };
        rig.until("the first frame", |core| {
            core.published && !core.first_frame
        });
        rig
    }
    fn session(&self) -> &Session {
        self.session.as_ref().unwrap_or_else(|| panic!("session"))
    }
    fn send(&self, command: Command) {
        self.session()
            .send(command)
            .unwrap_or_else(|e| panic!("send: {e}"));
    }
    fn ask(&self, command: Command) -> u64 {
        assert!(command.moves());
        self.session()
            .request(command)
            .unwrap_or_else(|e| panic!("request: {e}"))
    }
    fn text(&self, terminal: &str, text: &str) {
        self.input(&at(terminal), text);
    }
    fn input(&self, target: &Target, text: &str) {
        self.session()
            .send_to(target, ClientPaneInputEvent::TextCommit(text.into()))
            .unwrap_or_else(|e| panic!("input: {e}"));
    }
    fn core(&self) -> CoreLive {
        self.inbox
            .lock()
            .unwrap_or_else(|e| panic!("lock: {e}"))
            .core
            .clone()
    }
    fn until(&self, what: &str, done: impl Fn(&CoreLive) -> bool) {
        until(what, || done(&self.core()));
    }
    fn answered(&self, serial: u64) {
        self.until("an answer", |core| core.answered >= serial);
    }
    /// What the host received, by terminal, once `count` inputs are there.
    fn received(&self, count: usize) -> Vec<(String, String)> {
        until("the input", || self.probe.lock().inputs.len() >= count);
        self.probe
            .lock()
            .inputs
            .iter()
            .map(|(terminal, bytes)| {
                (
                    terminal.clone(),
                    String::from_utf8_lossy(bytes).into_owned(),
                )
            })
            .collect()
    }
    fn refused(&self) -> Vec<(Why, u32)> {
        self.session().refused.take()
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + BOUND;
    while !done() {
        assert!(Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn at(terminal: &str) -> Target {
    Target {
        generation: G,
        boot: format!("core-{G}"),
        target: InputTarget::Pane(terminal.into()),
    }
}
fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(terminal, text)| ((*terminal).into(), (*text).into()))
        .collect()
}

#[test]
fn input_reaches_the_pane_it_names_whatever_has_the_focus() {
    let rig = Rig::start();
    // In one go: the order of the queue decides, not the state drawn when
    // the input was typed.
    rig.text("t1", "before");
    let split = rig.ask(Command::Split);
    rig.text("t1", "after split");
    rig.text("t2", "new pane");
    rig.send(Command::Orientation);
    rig.send(Command::ToggleZoom);
    rig.text("t1", "after zoom");
    let focus = rig.ask(Command::Focus(0));
    rig.text("t2", "not focused");
    rig.text("t1", "focused");
    rig.answered(focus);
    assert!(split < focus);
    assert_eq!(
        rig.received(6),
        pairs(&[
            ("t1", "before"),
            ("t1", "after split"),
            ("t2", "new pane"),
            ("t1", "after zoom"),
            ("t2", "not focused"),
            ("t1", "focused"),
        ])
    );
    assert_eq!(rig.refused(), []);
}

/// A composition or a release the input core gives back when the place
/// changes is sent after the command that changed it.
#[test]
fn the_tab_left_still_takes_what_follows_the_switch() {
    let rig = Rig::start();
    rig.text("t1", "before");
    let new = rig.ask(Command::NewTab);
    rig.text("t1", "変換");
    rig.text("t2", "new tab");
    rig.answered(new);
    assert_eq!(
        rig.received(3),
        pairs(&[("t1", "before"), ("t1", "変換"), ("t2", "new tab")])
    );
    let attached = |core: &CoreLive| core.attached.as_deref().cloned().unwrap_or_default();
    assert_eq!(attached(&rig.core()), ["t2", "t1"]);

    // It is let go in time, and says so before it refuses.
    rig.until("the tab left to go", |core| attached(core) == ["t2"]);
    rig.text("t1", "too late");
    rig.text("t2", "still here");
    assert_eq!(rig.received(4)[3], ("t2".into(), "still here".into()));
    assert_eq!(rig.refused(), [(Why::TerminalGone, 1)]);
    assert!(!rig.session().finished());

    // Back again: attached once, and it takes input.
    let tab = rig
        .session()
        .sessions(
            rig.inbox
                .lock()
                .unwrap_or_else(|e| panic!("lock: {e}"))
                .input_epoch,
        )
        .into_iter()
        .find(|row| row.name == "default")
        .and_then(|row| row.tabs.into_iter().next())
        .unwrap_or_else(|| panic!("the first tab"));
    let back = rig.ask(Command::SelectTab(tab.id));
    rig.text("t1", "back");
    rig.answered(back);
    assert_eq!(rig.received(5)[4], ("t1".into(), "back".into()));
}

/// An image takes a while to upload. The tab it was pasted into stays
/// attached for it, and its path is typed there and nowhere else.
#[test]
fn a_paste_follows_its_terminal_after_a_switch() {
    let rig = Rig::start();
    rig.probe.lock().replies.push_back(None);
    let ticket = crate::handoff_ticket::PasteTicket::new(1);
    let (reply, outcome) = mpsc::sync_channel(1);
    rig.send(Command::PutImage {
        destination: at("t1"),
        ticket: ticket.clone(),
        bytes: b"png".to_vec(),
        reply,
    });
    let new = rig.ask(Command::NewTab);
    rig.answered(new);
    until("the upload", || rig.probe.lock().puts.len() == 1);
    // Longer than a tab without a paste stays.
    std::thread::sleep(Duration::from_millis(3500));
    rig.probe
        .lock()
        .releases
        .push((0, serde_json::json!({"path": "/tmp/paste.png", "bytes": 3})));
    let outcome = outcome
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("outcome: {e}"));
    assert!(outcome.result.is_ok(), "{:?}", outcome.result);
    assert_eq!(rig.received(1), pairs(&[("t1", "/tmp/paste.png")]));
    rig.until("the tab left to go", |core| {
        core.attached.as_deref().is_some_and(|all| all == &["t2"])
    });

    // Its terminal gone, a paste says so and goes nowhere.
    let (reply, outcome) = mpsc::sync_channel(1);
    rig.send(Command::PutImage {
        destination: at("t1"),
        ticket: crate::handoff_ticket::PasteTicket::new(2),
        bytes: b"png".to_vec(),
        reply,
    });
    let outcome = outcome
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("outcome: {e}"));
    assert!(outcome.result.is_err());
    assert_eq!(rig.received(1).len(), 1);
}

/// The promise: input for one connection, boot or terminal never reaches
/// another.
#[test]
fn input_for_another_connection_boot_or_terminal_is_refused() {
    let rig = Rig::start();
    let wrong = [
        Target {
            generation: G + 1,
            ..at("t1")
        },
        Target {
            boot: "core-41".into(),
            ..at("t1")
        },
        Target {
            boot: "boot-v1".into(),
            ..at("t1")
        },
        at("t2"),
        at("box/t1"),
        Target {
            target: InputTarget::Popup("t1".into()),
            ..at("t1")
        },
    ];
    for target in &wrong {
        rig.input(target, "leak");
    }
    rig.text("t1", "mine");
    assert_eq!(rig.received(1), pairs(&[("t1", "mine")]));
    assert_eq!(rig.refused(), [(Why::TerminalGone, wrong.len() as u32)]);
}

#[test]
fn a_pane_whose_program_ended_refuses_and_the_other_one_does_not() {
    let rig = Rig::start();
    let split = rig.ask(Command::Split);
    rig.answered(split);
    assert!(led(&rig, split));
    rig.text("t2", "exit\r");
    rig.until("the pane to close", |core| {
        core.attached.as_deref().is_some_and(|all| all == &["t1"])
    });
    rig.text("t2", "late");
    rig.text("t1", "alive");
    assert_eq!(rig.received(2), pairs(&[("t2", "exit\r"), ("t1", "alive")]));
    assert_eq!(rig.refused(), [(Why::TerminalGone, 1)]);
}

/// The SDK's own queue holds 1024 frames and answers "busy" beyond that,
/// which used to end the connection.
#[test]
fn a_stalled_link_loses_nothing_and_stays_connected() {
    let rig = Rig::start();
    rig.control.writing.arm();
    rig.control.write_mode.store(2, Ordering::Release);
    rig.text("t1", "0");
    until("the stall", || {
        rig.control.writing.reached.load(Ordering::Acquire)
    });
    for n in 1..3000 {
        rig.text("t1", &n.to_string());
        if n % 1000 == 0 {
            // Frames that need a place in the same queue.
            let size = Size::new(80 + (n / 100) as u16, 24).unwrap_or_else(|e| panic!("{e}"));
            rig.send(Command::Resize(size));
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    assert!(!rig.session().finished(), "the overflow ended it");
    assert!(rig.probe.lock().inputs.len() <= 1);
    rig.control.writing.resume();
    let received = rig.received(3000);
    assert!(
        received
            .iter()
            .enumerate()
            .all(|(n, input)| *input == ("t1".into(), n.to_string())),
        "lost, repeated or out of order"
    );
    assert_eq!(rig.refused(), []);
    assert!(!rig.session().finished());
}

#[test]
fn a_full_queue_is_refused_at_once() {
    let rig = Rig::start();
    let (entered, stopped) = mpsc::sync_channel(1);
    let (go, release) = mpsc::channel();
    rig.send(Command::PauseInput(crate::handoff::PublicationGate {
        entered,
        release,
    }));
    stopped
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the worker did not stop: {e}"));
    let mut accepted = 0;
    let refused = loop {
        match rig
            .session()
            .send_to(&at("t1"), ClientPaneInputEvent::TextCommit("x".into()))
        {
            Ok(()) => accepted += 1,
            Err(error) => break error,
        }
    };
    assert!(matches!(refused, crate::Error::InputQueue), "{refused}");
    // All that one answered switch can let go of fits.
    assert!(accepted >= 4096, "{accepted}");
    go.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    assert_eq!(rig.received(accepted).len(), accepted);
}

#[test]
fn what_was_typed_before_a_session_is_given_up_arrives() {
    let mut rig = Rig::start();
    for n in 0..600 {
        rig.text("t1", &n.to_string());
    }
    let refused = rig.session().refused.clone();
    drop(rig.session.take());
    let received = rig.received(600);
    assert!(
        received
            .iter()
            .enumerate()
            .all(|(n, input)| *input == ("t1".into(), n.to_string()))
    );
    until("the worker to end", || Arc::strong_count(&refused) == 1);
    assert_eq!(refused.take(), []);
}

#[test]
fn what_a_lost_link_did_not_write_is_counted() {
    let rig = Rig::start();
    rig.control.writing.arm();
    rig.control.write_mode.store(2, Ordering::Release);
    rig.text("t1", "written");
    until("the stall", || {
        rig.control.writing.reached.load(Ordering::Acquire)
    });
    for _ in 0..700 {
        rig.text("t1", "lost");
    }
    rig.probe.close.store(true, Ordering::Release);
    until("the host to go", || {
        rig.probe.closed.load(Ordering::Acquire)
    });
    rig.control.writing.resume();
    until("the worker to end", || rig.session().finished());
    let refused = rig.refused();
    assert!(
        matches!(refused.as_slice(), [(Why::TerminalGone, count)] if (690..=701).contains(count)),
        "{refused:?}"
    );
    assert!(matches!(
        rig.session()
            .send_to(&at("t1"), ClientPaneInputEvent::TextCommit("late".into())),
        Err(crate::Error::InputGone)
    ));
}

/// Whether command `serial` led to a terminal.
fn led(rig: &Rig, serial: u64) -> bool {
    rig.core().led.iter().any(|(of, _)| *of == serial)
}

#[test]
fn a_switch_is_answered_by_the_state_that_shows_it() {
    let rig = Rig::start();
    let split = rig.ask(Command::Split);
    rig.answered(split);
    rig.until("the new pane's frame", |core| !core.first_frame);

    for command in [
        Command::SelectTab("no such tab".into()),
        Command::FocusAddress("t9".into()),
        Command::Focus(7),
        Command::ClosePane("t9".into()),
        Command::CloseTab("no such tab".into()),
    ] {
        let serial = rig.ask(command);
        rig.answered(serial);
        assert!(!led(&rig, serial), "nothing happened");
    }
    // The pane that has the focus already: nothing moves, and it is there.
    let same = rig.ask(Command::FocusAddress("t2".into()));
    rig.answered(same);
    assert!(led(&rig, same));
}
