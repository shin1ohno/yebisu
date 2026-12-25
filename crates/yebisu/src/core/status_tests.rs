//! The Herdr 2 status poll (review e85e SF1, SF2): a list that never
//! returns holds neither input nor Resize, the poll stops and is joined when
//! its guard drops, and the join has a bound.
use super::*;
use crate::{
    core::{Command, Session, screen::probe},
    shell::single_pane::Mailbox,
};
use sheprd_backend::{ClientPaneInputEvent, Size};
use std::{
    sync::atomic::AtomicUsize,
    time::{Duration, Instant},
};

/// Generous for a loaded shared host; a blocked list waits far longer.
const BOUND: Duration = Duration::from_secs(10);

fn raw(address: &str) -> CoreStatus {
    CoreStatus {
        address: address.into(),
        status: None,
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + BOUND;
    while !done() {
        assert!(Instant::now() < deadline, "{what} not within {BOUND:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A listing that blocks until `release` is dropped, reporting each entry.
fn blocked_list() -> (List, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (entered_tx, entered) = mpsc::channel();
    let (release, wait) = mpsc::channel::<()>();
    let list: List = Box::new(move || {
        let _ = entered_tx.send(());
        let _ = wait.recv();
        None
    });
    (list, entered, release)
}

fn start(list: List, stop: Arc<AtomicBool>) -> StatusPoll {
    StatusPoll::start(
        list,
        StatusMailbox::default(),
        Arc::new(Mutex::new(Live::default())),
        stop,
        Duration::from_millis(1),
    )
    .unwrap_or_else(|e| panic!("poll: {e}"))
}

#[test]
fn a_list_that_never_returns_does_not_delay_input_or_resize() {
    let (list, entered, release) = blocked_list();
    let (backend, wire) = crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let inbox = Arc::new(Mutex::new(Live::default()));
    let generation = 41;
    let session = Session::start_with(
        "status-poll-blocked".into(),
        generation,
        inbox.clone(),
        move || Ok(backend),
        None,
        Mailbox::detached(),
        PollPlan {
            source: StatusSource::Custom(list),
            period: Duration::from_millis(1),
        },
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    entered
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the poll never listed: {e}"));
    let mut destination = None;
    wait_until("the first core frame", || {
        let live = inbox.lock().unwrap_or_else(PoisonError::into_inner).clone();
        destination = crate::terminal_input::destination(&live, generation);
        destination.is_some()
    });
    let destination = destination.unwrap_or_else(|| panic!("destination"));

    // One input reaches the core while the list is still blocked.
    let sent = Instant::now();
    session
        .send(Command::Input(
            destination,
            ClientPaneInputEvent::Paste("status-poll-input".into()),
        ))
        .unwrap_or_else(|e| panic!("input: {e}"));
    let delivered = loop {
        let left = BOUND.saturating_sub(sent.elapsed());
        let (_, bytes) = wire
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("input was not delivered within {BOUND:?}"));
        if bytes
            .windows(b"status-poll-input".len())
            .any(|w| w == b"status-poll-input")
        {
            break sent.elapsed();
        }
    };
    assert!(delivered < BOUND, "input took {delivered:?}");

    // One Resize reaches the worker while the list is still blocked.
    let whole = Size::new(97, 31).unwrap_or_else(|e| panic!("size: {e}"));
    session
        .send(Command::Resize(whole))
        .unwrap_or_else(|e| panic!("resize: {e}"));
    wait_until("the Resize", || {
        (1..=2).any(|count| !probe::calls_for(whole, count).is_empty())
    });
    assert!(
        entered.try_recv().is_err(),
        "fixture: the first list never returned while input and Resize went through"
    );
    drop(session);
    drop(release);
}

#[test]
fn the_poll_stops_and_is_joined_when_its_guard_drops() {
    let held = Arc::new(());
    let listing = held.clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let list: List = Box::new(move || {
        let _ = Arc::strong_count(&listing);
        counted.fetch_add(1, Ordering::AcqRel);
        Some(vec![raw("t1")])
    });
    let poll = start(list, Arc::new(AtomicBool::new(false)));
    wait_until("three lists", || calls.load(Ordering::Acquire) >= 3);
    let dropped = Instant::now();
    drop(poll);
    let took = dropped.elapsed();
    assert_eq!(
        Arc::strong_count(&held),
        1,
        "the poll thread ended (its listing dropped) before the guard's drop returned"
    );
    assert!(took < JOIN_BOUND, "an idle poll stops at once: {took:?}");
    let after = calls.load(Ordering::Acquire);
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(
        calls.load(Ordering::Acquire),
        after,
        "no list after the drop"
    );
}

#[test]
fn the_session_stop_ends_the_poll() {
    let held = Arc::new(());
    let listing = held.clone();
    let list: List = Box::new(move || {
        let _ = Arc::strong_count(&listing);
        None
    });
    let stop = Arc::new(AtomicBool::new(false));
    let _poll = start(list, stop.clone());
    stop.store(true, Ordering::Release);
    wait_until("the poll thread's end", || Arc::strong_count(&held) == 1);
}

#[test]
fn dropping_the_guard_during_a_list_that_never_returns_is_bounded() {
    let (list, entered, release) = blocked_list();
    let poll = start(list, Arc::new(AtomicBool::new(false)));
    entered
        .recv_timeout(BOUND)
        .unwrap_or_else(|e| panic!("the poll never listed: {e}"));
    let (done, took) = mpsc::channel();
    std::thread::spawn(move || {
        let dropped = Instant::now();
        drop(poll);
        let _ = done.send(dropped.elapsed());
    });
    let took = took
        .recv_timeout(JOIN_BOUND + BOUND)
        .unwrap_or_else(|_| panic!("dropping the guard waited on the blocked list"));
    assert!(
        took < JOIN_BOUND + Duration::from_secs(2),
        "the join waited {took:?}"
    );
    drop(release);
}

#[test]
fn a_changed_list_marks_the_live_dirty_once() {
    let mailbox = StatusMailbox::default();
    let inbox = Arc::new(Mutex::new(Live::default()));
    let _poll = StatusPoll::start(
        Box::new(|| Some(vec![raw("t2")])),
        mailbox.clone(),
        inbox.clone(),
        Arc::new(AtomicBool::new(false)),
        Duration::from_millis(1),
    )
    .unwrap_or_else(|e| panic!("poll: {e}"));
    wait_until("the first list", || {
        mailbox.latest() == Some(vec![raw("t2")])
            && inbox.lock().unwrap_or_else(PoisonError::into_inner).dirty
    });
    inbox.lock().unwrap_or_else(PoisonError::into_inner).dirty = false;
    std::thread::sleep(Duration::from_millis(30));
    assert!(
        !inbox.lock().unwrap_or_else(PoisonError::into_inner).dirty,
        "the same list does not draw again"
    );
}

#[test]
fn the_core_listing_fills_the_session_statuses() {
    let (backend, _wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let session = Session::start_with(
        "status-poll-core".into(),
        42,
        Arc::new(Mutex::new(Live::default())),
        move || Ok(backend),
        None,
        Mailbox::detached(),
        PollPlan {
            source: StatusSource::Core,
            period: Duration::from_millis(10),
        },
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    let mut listed = None;
    wait_until("the core's terminal.list", || {
        listed = session.statuses();
        listed.as_ref().is_some_and(|l| !l.is_empty())
    });
    let listed = listed.unwrap_or_default();
    assert!(
        listed.iter().any(|s| s.address == "t1") && listed.iter().all(|s| s.status.is_none()),
        "the mock's terminals, none reporting a status: {listed:?}"
    );
    assert_eq!(session.pids().get("t1"), Some(&100));
}

#[test]
fn test_sessions_start_without_a_poll() {
    let (backend, _wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let inbox = Arc::new(Mutex::new(Live::default()));
    let session = Session::start(
        "status-poll-off".into(),
        43,
        inbox.clone(),
        move || Ok(backend),
        None,
        Mailbox::detached(),
    )
    .unwrap_or_else(|e| panic!("start: {e}"));
    wait_until("the first core frame", || {
        inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .connected
    });
    std::thread::sleep(Duration::from_millis(50));
    assert!(session.statuses().is_none(), "no list in test builds");
}

#[test]
fn issue_747_the_list_keeps_the_names_given_and_tells_a_rename() {
    let list = |name: Option<&str>| -> Vec<Terminal> {
        let listed = |address: &str, name: Option<&str>| {
            serde_json::from_value(
                serde_json::json!({"address": address, "state": "live", "name": name}),
            )
            .unwrap_or_else(|e| panic!("terminal: {e}"))
        };
        vec![
            listed("t1", name),
            listed("t2", None),
            listed("t3", Some(" ")),
        ]
    };
    let mailbox = StatusMailbox::default();
    let read = |name| {
        let statuses = mailbox.note(Instant::now(), &list(name), ("", ""));
        mailbox.publish(statuses)
    };
    assert!(read(Some("fix\nlogin")));
    assert!(!read(Some("fix\nlogin")), "nothing changed");
    // Only the name differs: the pane's frame is drawn again.
    assert!(read(Some("review")));
    assert!(!read(Some("review")));
    let names = mailbox.names().into_iter().collect::<Vec<_>>();
    assert_eq!(names, [("t1".to_owned(), "review".to_owned())]);
    assert!(read(None) && mailbox.names().is_empty());
}

fn wire(value: serde_json::Value) -> Terminal {
    serde_json::from_value(value).unwrap_or_else(|e| panic!("wire terminal: {e}"))
}

/// Ctrl-C ended the agent, but nothing took back its last report.
#[test]
fn issue_767_an_agent_that_quit_is_not_working() {
    let mailbox = StatusMailbox::default();
    let list = |foreground: serde_json::Value| {
        let next = mailbox.note_now(&[wire(serde_json::json!({
            "address": "t1", "state": "live", "pid": 100, "argv": ["zsh"],
            "status": {"app": "opencode", "state": "working"}, "foreground": foreground,
        }))]);
        mailbox.publish(next);
        let latest = mailbox.latest().unwrap_or_default();
        let state = latest[0].status.as_ref().map(|status| status.state);
        (state, mailbox.busy().unwrap_or_default())
    };
    use sheprd_core_client::wire::StatusState::Working;
    assert_eq!(
        list(serde_json::json!({"pid": 120, "name": "opencode"})),
        (Some(Working), vec!["t1".to_owned()])
    );
    assert_eq!(
        list(serde_json::json!({"pid": 100, "name": "zsh"})),
        (None, Vec::new())
    );
}

/// The application's own source on a mock core whose `t1` works, with a
/// list every `period` while it sends no events.
struct Followed {
    host: crate::core_mock::Host,
    mailbox: StatusMailbox,
    inbox: Arc<Mutex<Live>>,
    _poll: StatusPoll,
}

impl Followed {
    fn start(period: Duration) -> Self {
        let host = crate::core_mock::Host::default();
        host.doc().report_unheard("t1", report("working"));
        let (backend, _) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        let (mailbox, inbox) = (StatusMailbox::default(), Arc::<Mutex<Live>>::default());
        let source = StatusSource::Core;
        let poll = PollPlan { source, period }
            .start(&backend, mailbox.clone(), inbox.clone(), Arc::default())
            .unwrap_or_else(|e| panic!("poll: {e}"))
            .unwrap_or_else(|| panic!("a poll"));
        let followed = Self {
            host,
            mailbox,
            inbox,
            _poll: poll,
        };
        followed.wait_for("working");
        followed
    }

    /// The time until `t1` reads as `state` and the view is told to draw.
    fn wait_for(&self, state: &str) -> Duration {
        let (from, state) = (Instant::now(), report(state)["state"].clone());
        wait_until("the state", || {
            let latest = self.mailbox.latest().unwrap_or_default();
            let t1 = latest.iter().find(|entry| entry.address == "t1");
            let now = t1.and_then(|entry| entry.status.as_ref()).map(|s| s.state);
            now == serde_json::from_value(state.clone()).ok()
                && std::mem::take(
                    &mut self
                        .inbox
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .dirty,
                )
        });
        from.elapsed()
    }

    fn lists(&self) -> usize {
        let methods = self.host.doc().methods();
        methods
            .iter()
            .filter(|method| *method == "terminal.list")
            .count()
    }
}

fn report(state: &str) -> serde_json::Value {
    serde_json::json!({"app": "claude", "state": state})
}

/// The core says at once that an agent stopped; waiting for the next list
/// would show it a second later, and a short state never.
#[test]
fn issue_379_a_change_is_shown_when_the_core_tells_it() {
    // With this period a second list never comes to help.
    let followed = Followed::start(Duration::from_secs(600));
    for state in ["idle", "working", "blocked"] {
        followed.host.doc().report("t1", report(state));
        let took = followed.wait_for(state);
        assert!(took < Duration::from_millis(900), "{state} took {took:?}");
    }
    assert_eq!(followed.lists(), 1);
}

#[test]
fn issue_1597_an_idle_host_is_not_asked_again_and_again() {
    let followed = Followed::start(Duration::from_millis(10));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(followed.lists(), 1, "the core tells the changes");
    let doc = followed.host.doc();
    doc.report("t1", report("idle"));
    followed.wait_for("idle");
    // A pulse that is over in 5 ms leaves the last state.
    doc.report("t1", report("working"));
    std::thread::sleep(Duration::from_millis(5));
    doc.report("t1", report("done"));
    followed.wait_for("done");
    assert_eq!(followed.lists(), 1);
    // Dropped events are made up for by one list.
    doc.report_unheard("t1", report("error"));
    doc.missed();
    followed.wait_for("error");
    assert_eq!(followed.lists(), 2);
    // Without a stream the lists carry on.
    doc.close_streams();
    doc.report_unheard("t1", report("blocked"));
    followed.wait_for("blocked");
    wait_until("lists again", || followed.lists() > 5);
}

/// The event that brought a terminal was lost: the next word of it asks for
/// the list, at once instead of a minute later, and only once.
#[test]
fn an_event_of_an_unlisted_terminal_asks_for_the_list() {
    let followed = Followed::start(Duration::from_millis(10));
    let doc = followed.host.doc();
    doc.report_unheard("t9", report("idle"));
    followed.host.set_live(&["t1", "t9"]);
    doc.report("t9", report("working"));
    wait_until("t9 is listed", || {
        let latest = followed.mailbox.latest().unwrap_or_default();
        latest.iter().any(|entry| entry.address == "t9")
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(followed.lists(), 2);
}

/// A list of `t3`, whose own process is `pid`: with `agent` it runs that,
/// without one its shell waits.
fn t3(pid: i32, agent: Option<&[&str]>) -> Vec<Terminal> {
    let (argv, report) = match agent {
        Some(argv) => (
            argv,
            Some(serde_json::json!({"app": argv[0], "state": "working"})),
        ),
        None => (&["-zsh"][..], None),
    };
    vec![wire(serde_json::json!({
        "address": "t3", "state": "live", "pid": pid, "argv": ["zsh"], "cwd": "/home/u/repo",
        "status": report,
        "foreground": {"pid": pid + i32::from(agent.is_some()), "name": argv[0], "argv": argv},
    }))]
}

#[test]
fn issue_429_an_agent_that_ended_with_its_host_can_be_resumed() {
    let pi: &[&str] = &["pi", "--session", "abc"];
    let mailbox = StatusMailbox::default();
    let _ = mailbox.note_now(&t3(100, Some(pi)));
    assert_eq!(mailbox.lost_agent("t3"), None, "it runs");
    let _ = mailbox.note_now(&[]);
    let _ = mailbox.note_now(&t3(200, None));
    let lost = mailbox
        .lost_agent("t3")
        .unwrap_or_else(|| panic!("a record"));
    assert_eq!(lost.kind.label(), "pi");
    assert_eq!(lost.folder, "/home/u/repo");
    assert_eq!(lost.session.as_deref(), Some("abc"));
    let line = lost.resume().unwrap_or_default();
    assert_eq!(line, "pi --session abc", "and no Return");
    // It is offered until an agent runs there again.
    let _ = mailbox.note_now(&t3(200, Some(&["vim"])));
    assert_eq!(mailbox.lost_agent("t3"), None, "the shell is busy");
    let _ = mailbox.note_now(&t3(200, None));
    assert_eq!(mailbox.lost_agent("t3"), Some(lost));
    let _ = mailbox.note_now(&t3(200, Some(pi)));
    let _ = mailbox.note_now(&t3(200, None));
    assert_eq!(mailbox.lost_agent("t3"), None, "the person ended it");
}

#[test]
fn a_resume_line_never_guesses_a_session_nor_types_what_a_shell_would_run() {
    let line = |argv: &[&str]| {
        let mailbox = StatusMailbox::default();
        let _ = mailbox.note_now(&t3(100, Some(argv)));
        let _ = mailbox.note_now(&t3(200, None));
        mailbox.lost_agent("t3").and_then(|lost| lost.resume())
    };
    for (argv, expected) in [
        (&["pi"][..], Some("pi --resume")),
        (&["pi", "--session", "a; rm -rf ~"], Some("pi --resume")),
        (&["pi", "--session", "a\rb"], Some("pi --resume")),
        (&["pi", "--session=$(x)"], Some("pi --resume")),
        (
            &["claude", "-r", "0b7c-1f"],
            Some("claude --resume 0b7c-1f"),
        ),
        (&["claude", "--resume", "--model"], Some("claude --resume")),
        (&["codex", "resume", "0199"], Some("codex resume 0199")),
        (&["codex"], Some("codex resume")),
        (&["gemini"], None),
        (&["vim"], None),
    ] {
        assert_eq!(line(argv).as_deref(), expected, "{argv:?}");
    }
}

/// The app itself was ended in between: the agents are remembered on disk,
/// for their own core only, until the host is deleted.
#[test]
fn remembered_agents_outlive_the_app() -> crate::Result<()> {
    let root = std::env::temp_dir().join(format!("yebisu-agents-{}", std::process::id()));
    let open = |core: &str| {
        let mailbox = StatusMailbox::default();
        mailbox.remember(Some(root.clone()), "mac", core, Arc::default());
        mailbox
    };
    let _ = open("core-a").note_now(&t3(100, Some(&["pi", "--session", "abc"])));
    let other = open("core-b");
    let _ = other.note_now(&t3(200, None));
    assert_eq!(other.lost_agent("t3"), None);
    let _ = open("core-a").note_now(&t3(200, None));
    let again = open("core-a");
    let _ = again.note_now(&t3(200, None));
    let session = again.lost_agent("t3").and_then(|lost| lost.session);
    assert_eq!(session.as_deref(), Some("abc"));
    assert!(crate::core::store::sessions(Some(&root), "mac")?.is_empty());
    crate::core::store::forget_host(Some(&root), "mac")?;
    let gone = open("core-a");
    let _ = gone.note_now(&t3(200, None));
    assert_eq!(gone.lost_agent("t3"), None);
    std::fs::remove_dir_all(root)?;
    Ok(())
}

/// A core that drops its events all the time is not asked all the time.
#[test]
fn a_flood_of_missed_events_asks_once_a_period() {
    let followed = Followed::start(Duration::from_millis(200));
    let doc = followed.host.doc();
    let from = Instant::now();
    while from.elapsed() < Duration::from_millis(600) {
        doc.missed();
        std::thread::sleep(Duration::from_millis(4));
    }
    let most = 2 + from.elapsed().as_millis() as usize / 200;
    let lists = followed.lists();
    assert!((2..=most).contains(&lists), "{lists} lists, at most {most}");
    doc.report_unheard("t1", report("idle"));
    doc.missed();
    followed.wait_for("idle");
}

/// A list that fails once leaves the state on screen; the next one, soon
/// after, has what changed in between.
#[test]
fn a_failed_check_is_asked_again_soon() {
    let followed = Followed::start(Duration::from_millis(50));
    let doc = followed.host.doc();
    doc.fail_lists(1);
    doc.report_unheard("t1", report("idle"));
    doc.missed();
    followed.wait_for("idle");
}

/// The core names no foreground while a program ends: that takes away nothing
/// that was known of it. Another process is another matter.
#[test]
fn a_command_is_remembered_while_the_core_names_no_foreground() {
    let mailbox = StatusMailbox::default();
    let listed = |pid: Option<i32>, front: Option<&[&str]>| {
        let front = front.map(|argv| serde_json::json!({"pid": 100, "argv": argv}));
        let terminal = wire(serde_json::json!({"address": "t1", "state": "live",
            "argv": ["zsh"], "pid": pid, "foreground": front}));
        mailbox.note_now(&[terminal]);
        mailbox.ran_command("t1")
    };
    assert!(!listed(Some(100), None));
    assert!(listed(Some(100), Some(&["claude"])));
    assert!(listed(Some(100), None));
    assert!(!listed(Some(200), None), "started again");
    assert!(listed(Some(100), Some(&["claude"])));
    assert!(!listed(None, None), "lost");
    assert!(listed(Some(100), Some(&["claude"])));
    assert!(!listed(Some(100), Some(&["zsh"])));

    // `bash -lc 'claude; exec bash'` ends as the shell that it had become.
    let ends = |front: &[&str]| {
        let mut terminal = serde_json::json!({"address": "t2", "state": "live", "pid": 100,
            "argv": ["bash", "-lc", "claude; exec bash"],
            "foreground": {"pid": 100, "argv": front}});
        mailbox.note_now(&[wire(terminal.clone())]);
        terminal["foreground"] = serde_json::Value::Null;
        mailbox.note_now(&[wire(terminal.clone())]);
        (terminal["state"], terminal["pid"]) = ("finished".into(), serde_json::Value::Null);
        mailbox.note_now(&[wire(terminal)]);
        mailbox.note_now(&[]);
        mailbox.ran_command("t2")
    };
    assert!(ends(&["bash", "-lc", "claude; exec bash"]));
    assert!(!ends(&["bash"]));
}

/// Nothing says that a core tells what happens on another machine: its
/// terminals are asked for every period, and only while there are some.
#[test]
fn another_machines_terminals_are_asked_for_only_while_they_are_listed() {
    let followed = Followed::start(Duration::from_millis(100));
    assert_eq!(followed.lists(), 1);
    let doc = followed.host.doc();
    followed.host.set_live(&["t1", "box/t7"]);
    doc.missed();
    wait_until("lists again", || followed.lists() >= 4);
    let (from, before) = (Instant::now(), followed.lists());
    std::thread::sleep(Duration::from_millis(500));
    let most = from.elapsed().as_millis() / 100 + 1;
    assert!((followed.lists() - before) as u128 <= most, "one a period");
    followed.host.set_live(&["t1"]);
    std::thread::sleep(Duration::from_millis(300));
    let after = followed.lists();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(followed.lists(), after);
}
