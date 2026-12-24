//! One request or one pane that fails, through the real worker: the session,
//! its other panes and its other tabs stay.
use super::{Command, Session, SessionTarget, status};
use crate::{core_mock::Host, live::Live, terminal_input::destination};
use sheprd_backend::{ClientPaneInputEvent, Size};
use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

const GENERATION: u64 = 3;
const NO_SHELL: &str = "cannot start \"pwsh.exe\": pwsh.exe: not found on PATH";
const UNREACHABLE: &str = "cannot reach box: no answer within 20 s";

struct Rig {
    session: Session,
    inbox: Arc<Mutex<Live>>,
    wire: mpsc::Receiver<(u32, Vec<u8>)>,
}

impl Rig {
    /// The `default` session of `host`, listing every 50 ms as the app does
    /// every second.
    fn start(host: &Host) -> Self {
        let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
        let inbox = Arc::new(Mutex::new(Live::default()));
        let session = Session::start_with(
            "pane-faults".into(),
            GENERATION,
            inbox.clone(),
            move || Ok(backend),
            None,
            crate::shell::single_pane::Mailbox::detached(),
            status::PollPlan {
                source: status::StatusSource::Core,
                period: Duration::from_millis(50),
            },
        )
        .unwrap_or_else(|e| panic!("start: {e}"));
        Self {
            session,
            inbox,
            wire,
        }
    }

    fn live<T>(&self, read: impl FnOnce(&Live) -> T) -> T {
        read(&self.inbox.lock().unwrap_or_else(PoisonError::into_inner))
    }

    #[track_caller]
    fn until(&self, what: &str, done: impl Fn(&Live) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.live(&done) {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?} finished={} screen={:?}",
                self.live(|live| live.status.clone()),
                self.session.finished(),
                self.live(text),
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn send(&self, command: Command) {
        self.session
            .send(command)
            .unwrap_or_else(|e| panic!("send: {e}"));
    }

    fn type_text(&self, typed: &str) {
        let to = self
            .live(|live| destination(live, GENERATION))
            .unwrap_or_else(|| panic!("the pane takes no input"));
        self.send(Command::Input(
            to,
            ClientPaneInputEvent::TextCommit(typed.into()),
        ));
    }

    /// The bytes that reach a terminal next.
    #[track_caller]
    fn received(&self) -> Vec<u8> {
        self.wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("nothing reached the terminal: {e}"))
            .1
    }

    /// The tabs of the session's own row: each one's panes.
    fn tabs(&self) -> Vec<Vec<String>> {
        let epoch = self.live(|live| live.input_epoch);
        self.session
            .sessions(epoch)
            .into_iter()
            .filter(|row| row.name == "default")
            .flat_map(|row| row.tabs)
            .map(|tab| tab.panes)
            .collect()
    }
}

fn text(live: &Live) -> String {
    live.surface
        .as_ref()
        .map(|s| s.frame.cells.iter().map(|c| c.symbol.as_str()).collect())
        .unwrap_or_default()
}

fn drawn(live: &Live) -> Vec<String> {
    live.surface
        .iter()
        .flat_map(|surface| &surface.panes)
        .map(|pane| pane.pane_id.clone())
        .collect()
}

fn host(terminals: &[&str]) -> Host {
    let host = Host::default();
    host.set_live(terminals);
    host
}

/// t1 in one tab and `box/t7`, of another machine, in the tab in use.
fn with_box() -> (Host, Rig) {
    let host = host(&[]);
    let rig = Rig::start(&host);
    rig.until("the first tab", |live| drawn(live) == ["t1"]);
    host.set_live(&["t1", "box/t7"]);
    rig.send(Command::FocusAddress("box/t7".into()));
    rig.until("the tab of box", |live| {
        drawn(live) == ["box/t7"] && text(live).contains('$')
    });
    (host, rig)
}

#[test]
fn issue_967_a_refused_shell_keeps_the_host_and_its_panes() {
    let host = host(&[]);
    let rig = Rig::start(&host);
    rig.until("the first tab", |live| text(live).contains('$'));
    host.faults().refuse("terminal.run", "", NO_SHELL);
    for command in [Command::NewTab, Command::Split] {
        rig.send(Command::Focus(0));
        rig.until("the last reason goes", |live| !live.status.contains("PATH"));
        rig.send(command);
        rig.until("the reason", |live| {
            live.connected && live.status.contains("pwsh.exe: not found on PATH")
        });
        // A frame of the running pane does not paint the reason away.
        rig.send(Command::Resize(
            Size::new(90, 30).unwrap_or_else(|e| panic!("size: {e}")),
        ));
        rig.until("the resized frame", |live| {
            live.surface.as_ref().is_some_and(|s| s.frame.width == 90)
        });
        rig.live(|live| assert!(live.status.contains("not found on PATH"), "{}", live.status));
        rig.send(Command::Resize(
            Size::new(80, 24).unwrap_or_else(|e| panic!("size: {e}")),
        ));
        rig.until("the size before", |live| {
            live.surface.as_ref().is_some_and(|s| s.frame.width == 80)
        });
        assert_eq!(rig.live(drawn), ["t1"]);
    }
    rig.type_text("x");
    assert_eq!(rig.received(), b"x");
    assert!(!rig.session.finished());
}

#[test]
fn issue_967_a_host_without_a_shell_connects_with_no_tab_and_the_reason() {
    let host = host(&[]);
    host.faults().refuse("terminal.run", "", NO_SHELL);
    let rig = Rig::start(&host);
    rig.until("the reason", |live| {
        live.connected && live.status.contains("pwsh.exe: not found on PATH")
    });
    assert!(rig.tabs().is_empty());
    rig.send(Command::Resize(
        Size::new(90, 30).unwrap_or_else(|e| panic!("size: {e}")),
    ));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!rig.session.finished());
    rig.live(|live| assert!(live.status.contains("not found on PATH"), "{}", live.status));
    // Once the host can start one, New Tab works on the same connection.
    host.faults().allow("terminal.run", "");
    rig.send(Command::NewTab);
    rig.until("the tab", |live| drawn(live) == ["t1"]);
}

#[test]
fn issue_1883_a_tab_of_an_unreachable_machine_closes() {
    let (host, rig) = with_box();
    host.faults().refuse("terminal.kill", "box/t7", UNREACHABLE);
    let tab = rig.tabs().len() - 1;
    assert_eq!(rig.tabs()[tab], ["box/t7"]);
    rig.send(Command::CloseTab("box/t7".into()));
    rig.until("the tab of t1", |live| drawn(live) == ["t1"]);
    assert_eq!(rig.tabs(), [["t1"]]);
    rig.live(|live| {
        assert!(live.connected);
        assert!(
            live.status.contains("may still run on box"),
            "{}",
            live.status
        );
    });
}

#[test]
fn issue_1883_a_pane_of_an_unreachable_machine_closes_and_a_local_one_stays() {
    let (host, rig) = with_box();
    host.faults()
        .refuse("terminal.kill", "", "the terminal is busy");
    rig.send(Command::Split);
    rig.until("the split", |live| drawn(live).len() == 2);
    rig.send(Command::ClosePane("t2".into()));
    rig.until("the refusal", |live| {
        live.status.contains("Could not close")
    });
    assert_eq!(rig.live(drawn), ["box/t7", "t2"]);
    rig.send(Command::ClosePane("box/t7".into()));
    rig.until("the pane of box closes", |live| drawn(live) == ["t2"]);
    assert!(!rig.session.finished());
}

#[test]
fn issue_1883_a_machine_that_is_away_does_not_take_the_connection_with_it() {
    let host = host(&["t1", "box/t7"]);
    host.faults()
        .refuse("terminal.attach", "box/t7", UNREACHABLE);
    let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    let inbox = Arc::new(Mutex::new(Live::default()));
    // As after a relaunch: the saved tab in use is box's.
    let session = Session::start_worker(
        SessionTarget {
            host: "pane-faults".into(),
            name: "default".into(),
            focus: Some("box/t7".into()),
            expected_core_id: None,
            initial_doc_selection: None,
        },
        (GENERATION, inbox.clone()),
        move || Ok(backend),
        None,
        crate::shell::single_pane::Mailbox::detached(),
        (
            status::PollPlan {
                source: status::StatusSource::Core,
                period: Duration::from_millis(50),
            },
            super::herdr_doc_sync::DocPlan::default(),
        ),
        super::Discovery::default(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let rig = Rig {
        session,
        inbox,
        wire,
    };
    rig.send(Command::Resize(
        Size::new(80, 24).unwrap_or_else(|e| panic!("size: {e}")),
    ));
    rig.until("the pane says why", |live| {
        live.connected && text(live).contains("box is not reachable")
    });
    assert!(rig.live(|live| destination(live, GENERATION)).is_none());
    // Back: the pane attaches by itself.
    host.faults().allow("terminal.attach", "box/t7");
    rig.until("the terminal of box", |live| {
        text(live).contains('$') && !live.status.contains("not reachable")
    });
    rig.type_text("x");
    assert_eq!(rig.received(), b"x");
}

#[test]
fn issue_920_a_restarted_terminal_comes_back_in_its_pane() {
    let host = host(&["t1"]);
    let rig = Rig::start(&host);
    rig.send(Command::FocusAddress("t1".into()));
    rig.until("t1", |live| {
        drawn(live) == ["t1"] && text(live).contains('$')
    });
    let before = attaches(&host, "t1");
    host.faults().runs("t1", 200, "BACK");
    host.faults().close_streams("t1", "signaled");
    rig.until("the new shell", |live| {
        text(live).contains("BACK") && !live.status.contains("ended")
    });
    assert_eq!(attaches(&host, "t1"), before + 1);
    rig.type_text("x");
    assert_eq!(rig.received(), b"x");
}

#[test]
fn issue_920_a_split_pane_waits_for_its_restarted_terminal() {
    let host = host(&[]);
    let rig = Rig::start(&host);
    rig.until("the first tab", |live| text(live).contains('$'));
    rig.send(Command::Split);
    rig.until("the split", |live| drawn(live) == ["t1", "t2"]);
    host.faults().runs("t2", 200, "BACK");
    host.faults().close_streams("t2", "signaled");
    rig.until("the new shell", |live| text(live).contains("BACK"));
    assert_eq!(rig.live(drawn), ["t1", "t2"]);
    // One whose terminal is gone still closes.
    host.end("t2", "killed");
    host.faults().close_streams("t2", "killed");
    rig.until("the pane closes", |live| drawn(live) == ["t1"]);
}

fn attaches(host: &Host, terminal: &str) -> usize {
    host.doc()
        .attachments()
        .iter()
        .filter(|address| *address == terminal)
        .count()
}
