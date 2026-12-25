//! What the terminals not on this screen are asked for: herdr-app #756, #905
//! and #2145, on the private core peer.
use super::ENDED_CHECK;
use crate::{
    core::{
        Command, Session,
        herdr_doc_sync::{DocPlan, DocSource},
        store::Saved,
    },
    core_mock::Host,
    live::Live,
    shell::single_pane::{ColumnMetrics, Mailbox},
};
use sheprd_backend::{Size, TerminalId};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const BOUND: Duration = Duration::from_secs(20);
/// Time for everything a rested width causes to reach the peer.
const LONGER: Duration = Duration::from_millis(900);

fn cells(cols: u16, rows: u16) -> Size {
    Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"))
}

struct Worker {
    host: Host,
    session: Session,
    inbox: Arc<Mutex<Live>>,
}

impl Worker {
    fn start(host: Host, column: Mailbox, doc: DocSource) -> Self {
        let (backend, _receipts) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        let inbox = Arc::new(Mutex::new(Live::default()));
        let session = Session::start_doc(
            "off-screen".into(),
            1,
            inbox.clone(),
            move || Ok(backend),
            None,
            column,
            DocPlan {
                source: doc,
                period: Duration::from_millis(50),
            },
        )
        .unwrap_or_else(|e| panic!("start: {e}"));
        let worker = Self {
            host,
            session,
            inbox,
        };
        worker.until("connected", |live| live.connected);
        worker
    }

    /// Tabs `t1` and `t2`, both drawn once at 100x30; `t2` is on screen.
    fn two_tabs() -> Self {
        let host = Host::default();
        host.set_live(&[]);
        let column = Mailbox::detached();
        column.note_size(cells(100, 30));
        let worker = Self::start(host, column, DocSource::Off);
        worker.send(Command::NewTab);
        worker.wait("t2 is drawn", |host| host.sizes().of("t2") == (100, 30));
        // What the first width still causes is over.
        worker.send(Command::Resize(cells(100, 30)));
        std::thread::sleep(LONGER);
        worker.host.sizes().clear();
        worker
    }

    fn send(&self, command: Command) {
        let sent = self.session.send(command);
        sent.unwrap_or_else(|e| panic!("command: {e}"));
    }

    fn until(&self, what: &str, done: impl Fn(&Live) -> bool) {
        let deadline = Instant::now() + BOUND;
        while !done(&self.inbox.lock().unwrap_or_else(PoisonError::into_inner)) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait(&self, what: &str, done: impl Fn(&Host) -> bool) {
        let deadline = Instant::now() + BOUND;
        while !done(&self.host) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Every size asked for `terminal` since the last `clear`.
    fn asked(&self, terminal: &str) -> Vec<(u16, u16)> {
        let sent = self.host.sizes().sent(terminal);
        sent.iter().map(|sent| sent.size).collect()
    }
}

#[test]
fn issue_2145_a_hidden_tab_has_its_new_width_before_it_is_shown() {
    let worker = Worker::two_tabs();
    worker.send(Command::Resize(cells(60, 30)));
    worker.wait("the hidden tab follows", |host| {
        host.sizes().of("t1") == (60, 30)
    });
    // Shown, it is asked for nothing else, so its program draws once.
    worker.send(Command::SelectTab("t1".into()));
    worker.until("t1 is drawn", |live| {
        let surface = live.surface.as_ref();
        surface.is_some_and(|s| s.panes.iter().any(|pane| pane.pane_id == "t1"))
    });
    std::thread::sleep(LONGER);
    for terminal in ["t1", "t2"] {
        let asked = worker.asked(terminal);
        assert!(!asked.is_empty(), "{terminal}");
        assert!(
            asked.iter().all(|size| *size == (60, 30)),
            "{terminal}: {asked:?}"
        );
    }
}

/// One move of the window is one size for a hidden tab too.
#[test]
fn issue_2145_a_hidden_tab_waits_for_the_width_to_rest() {
    let worker = Worker::two_tabs();
    for cols in [90, 80, 70, 60] {
        worker.send(Command::Resize(cells(cols, 30)));
        std::thread::sleep(Duration::from_millis(50));
    }
    worker.wait("the hidden tab follows", |host| {
        host.sizes().of("t1") == (60, 30)
    });
    assert_eq!(worker.asked("t1"), [(60, 30)]);
}

/// The borders of a split take cells from the size asked for: going from a
/// tab with one pane to a split and back moves no window, so nothing hidden is
/// asked for another width. A moved window gives each tab its own.
#[test]
fn issue_2145_a_tab_drawn_with_borders_is_no_new_width_for_the_others() {
    let metrics = |width: f32| ColumnMetrics {
        width,
        height: 800.,
        cell_width: 8.,
        cell_height: 20.,
        scale: 1.,
        focus_only: false,
        margin: Default::default(),
    };
    let id = |id: &str| TerminalId::new(id).unwrap_or_else(|e| panic!("{e}"));
    let tab = Saved {
        ids: vec![id("t2"), id("t3")],
        ..Saved::default()
    };
    let split = tab.layout().unwrap_or_else(|| panic!("tree"));
    let one = |width| metrics(width).whole().unwrap_or_else(|| panic!("whole"));
    let two = |width| {
        let size = metrics(width).split_size(&split);
        size.unwrap_or_else(|| panic!("split"))
    };
    assert_ne!(one(1200.).cols(), two(1200.).cols());

    let host = Host::default();
    host.set_live(&[]);
    let column = Mailbox::detached();
    column.publish(Some(metrics(1200.)));
    let worker = Worker::start(host, column.clone(), DocSource::Off);
    worker.send(Command::NewTab);
    worker.send(Command::Resize(one(1200.)));
    worker.send(Command::SplitInDirection(false));
    worker.wait("the split", |host| !host.sizes().sent("t3").is_empty());
    std::thread::sleep(LONGER);
    worker.host.sizes().clear();
    worker.send(Command::Resize(two(1200.)));
    std::thread::sleep(LONGER);
    assert_eq!(worker.asked("t1"), [], "no window moved");

    column.publish(Some(metrics(1000.)));
    worker.send(Command::Resize(two(1000.)));
    let wanted = one(1000.);
    worker.wait("the hidden tab follows", |host| {
        host.sizes().of("t1") == (wanted.cols(), wanted.rows())
    });
    assert_eq!(worker.asked("t1").len(), 1);
}

/// Another computer shows the hidden tab at its own size (#905).
#[test]
fn issue_905_a_hidden_tab_another_screen_sized_is_left_alone() {
    let worker = Worker::two_tabs();
    worker.host.sizes().set("t1", (84, 30));
    worker.send(Command::Resize(cells(60, 30)));
    worker.wait("the tab on screen is sized", |host| {
        host.sizes().of("t2") == (60, 30)
    });
    std::thread::sleep(LONGER);
    assert_eq!(worker.asked("t1"), []);
}

/// The software keyboard opens and closes all day.
#[test]
fn issue_2145_a_height_alone_leaves_hidden_tabs_alone() {
    let worker = Worker::two_tabs();
    worker.send(Command::Resize(cells(100, 12)));
    worker.wait("the tab on screen is sized", |host| {
        host.sizes().of("t2") == (100, 12)
    });
    std::thread::sleep(LONGER);
    assert_eq!(worker.asked("t1"), []);
}

/// It takes the height as it is shown, with the attach, and no frame of it
/// has the old one.
#[test]
fn issue_2145_a_hidden_tab_has_the_right_height_as_soon_as_it_is_shown() {
    let worker = Worker::two_tabs();
    worker.send(Command::Resize(cells(100, 12)));
    worker.wait("the tab on screen is sized", |host| {
        host.sizes().of("t2") == (100, 12)
    });
    std::thread::sleep(LONGER);
    worker.send(Command::SelectTab("t1".into()));
    let mut frames = 0;
    let end = Instant::now() + LONGER;
    while Instant::now() < end {
        let live = worker.inbox.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(surface) = &live.surface
            && surface.panes.iter().any(|pane| pane.pane_id == "t1")
        {
            assert_eq!((surface.frame.width, surface.frame.height), (100, 12));
            let rows = surface.panes[0].scroll.map(|scroll| scroll.viewport_rows);
            assert!(rows.is_none_or(|rows| rows == 12), "{rows:?} rows");
            frames += 1;
        }
        drop(live);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(frames > 0, "t1 was not drawn");
    let sent = worker.host.sizes().sent("t1");
    assert_eq!(sent.first().map(|sent| sent.attach), Some(true), "{sent:?}");
    assert!(sent.iter().all(|sent| sent.size == (100, 12)), "{sent:?}");
}

/// The space of another host than the one on screen, drawn before.
#[test]
fn issue_756_a_space_off_screen_follows_the_width_unless_it_was_taken() {
    let worker = Worker::two_tabs();
    worker.host.sizes().set("t1", (84, 30));
    worker.send(Command::Refit(cells(60, 30)));
    worker.wait("its drawn tab follows", |host| {
        host.sizes().of("t2") == (60, 30)
    });
    worker.host.sizes().set("t2", (144, 36));
    worker.send(Command::Refit(cells(120, 30)));
    std::thread::sleep(LONGER);
    assert_eq!(worker.asked("t1"), [], "taken by another screen");
    assert_eq!(worker.asked("t2"), [(60, 30)], "taken since");
    // On screen again it takes both the size and the terminal back.
    worker.send(Command::Resize(cells(120, 30)));
    worker.wait("drawn again", |host| host.sizes().of("t2") == (120, 30));
}

/// Connected in the background: another computer shows its terminal.
#[test]
fn issue_905_a_space_nobody_opened_attaches_nothing_until_it_is_drawn() {
    let host = Host::default();
    host.set_live(&[]);
    let column = Mailbox::detached().unseen();
    let worker = Worker::start(host, column, DocSource::Off);
    worker.host.sizes().set("t1", (144, 36));
    // The window's moves are no look at it.
    worker.send(Command::Refit(cells(120, 30)));
    std::thread::sleep(LONGER);
    assert_eq!(worker.asked("t1"), []);
    assert_eq!(worker.host.sizes().of("t1"), (144, 36));
    worker.until("its rows without a frame", |live| {
        live.connected && live.snapshot.is_some() && live.surface.is_none()
    });
    worker.session.note_size(cells(97, 31));
    worker.send(Command::Show);
    worker.until("drawn", |live| {
        let surface = live.surface.as_ref();
        surface.is_some_and(|s| (s.frame.width, s.frame.height) == (97, 31))
    });
    std::thread::sleep(LONGER);
    let sent = worker.host.sizes().sent("t1");
    assert_eq!(sent.iter().filter(|sent| sent.attach).count(), 1);
    assert!(sent.iter().all(|sent| sent.size == (97, 31)), "{sent:?}");
}

/// Its program ends while nobody is attached to see it.
#[test]
fn issue_905_a_space_at_rest_still_drops_an_ended_terminal() {
    let host = Host::default();
    host.set_live(&[]);
    let worker = Worker::start(host, Mailbox::detached().unseen(), DocSource::Off);
    worker.host.end("t1", "exited");
    std::thread::sleep(ENDED_CHECK);
    worker.until("the tab closes", |live| live.status.contains("No tabs"));
}

/// Another computer gives the space other panes while this iPad shows
/// another host.
#[test]
fn issue_905_a_layout_changed_elsewhere_is_not_taken_over() {
    let fixture = |text: &str| -> serde_json::Value {
        serde_json::from_str(text).unwrap_or_else(|e| panic!("fixture: {e}"))
    };
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3"]);
    host.doc().set_silent(fixture(include_str!(
        "../../../fixtures/herdr-app/tree-stack.json"
    )));
    let column = Mailbox::detached();
    column.note_size(cells(200, 60));
    let worker = Worker::start(host, column, DocSource::Core);
    worker.wait("the stack is drawn", |host| {
        host.sizes().of("t1") == (200, 60)
    });
    worker.send(Command::Refit(cells(200, 60)));
    std::thread::sleep(LONGER);
    worker.host.sizes().clear();
    worker.host.doc().set_external(fixture(include_str!(
        "../../../fixtures/herdr-app/tree-three-panes.json"
    )));
    worker.until("the new layout is known", |live| {
        live.connected && live.surface.is_none()
    });
    std::thread::sleep(LONGER);
    for terminal in ["t1", "t2", "t3"] {
        assert_eq!(worker.asked(terminal), [], "{terminal}");
    }
    worker.send(Command::Resize(cells(200, 60)));
    worker.wait("drawn, it is this iPad's", |host| {
        !host.sizes().sent("t3").is_empty()
    });
}
