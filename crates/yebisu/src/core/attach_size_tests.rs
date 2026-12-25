//! What size the worker asks a host's terminals for. A program reflows at
//! each size its terminal takes, on every screen that shows it, so a
//! connection starts at the size its view has (herdr-app #1276), and a pane
//! that is not drawn keeps the size it had (#1263).
use super::{
    Command, InitialDocSelection, Session, SessionTarget,
    herdr_doc_sync::{DocPlan, DocSource},
};
use crate::{
    app::Smoke,
    core_mock::{Host, doc::startup_probe, paste::Probe},
    live::Live,
    shell::single_pane::{ColumnMetrics, Mailbox},
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use sheprd_backend::Size;
use std::{
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

/// Columns and rows.
type Cells = (u16, u16);

const BOUND: Duration = Duration::from_secs(20);
/// The space of `tree-three-panes.json`, drawn as three panes.
const THREE: &str = "sp00000000000000000000000000000005";

fn cells(cols: u16, rows: u16) -> Size {
    Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"))
}

fn document(host: &Host, text: &str) {
    host.doc()
        .set_silent(serde_json::from_str(text).unwrap_or_else(|e| panic!("fixture: {e}")));
}

/// Every size asked for `terminal` since the last `clear`.
fn asked(host: &Host, terminal: &str) -> Vec<Cells> {
    let sent = host.sizes().sent(terminal);
    sent.iter().map(|sent| sent.size).collect()
}

fn pump(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + BOUND;
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Draws until the frames keep the size the view asks for: the first frame
/// of a split shows its borders, and the next one asks for less.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext, what: &str, panes: usize) {
    for _ in 0..10 {
        pump(view, cx, what, |this| settled(this, panes));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The frame shown has the size the view asked for.
fn settled(this: &Smoke, panes: usize) -> bool {
    let shown = this.terminal.live.surface.as_ref();
    this.terminal.live.connected
        && shown.is_some_and(|surface| {
            surface.panes.len() == panes
                && this.terminal.size.is_some_and(|asked| {
                    (surface.frame.width, surface.frame.height)
                        == (asked.surface_size.cols, asked.surface_size.rows)
                })
        })
}

fn connect(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    host: &Host,
    target: SessionTarget,
) -> Probe {
    let probe = Probe::default();
    let (backend, _receipts) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(backend);
        this.connect_core_target(target, cx)
            .unwrap_or_else(|e| panic!("connect: {e}"));
    });
    probe
}

/// Connects `target` in a drawn window, loses the link and connects again;
/// returns what the second connection asked for each of `terminals`, and
/// what each had before it.
fn reconnected(
    cx: &mut TestAppContext,
    host: &Host,
    target: impl Fn() -> SessionTarget,
    terminals: &[&str],
) -> Vec<(Cells, Vec<Cells>)> {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, _| this.select_host("attach-size"));
    let probe = connect(&view, cx, host, target());
    settle(&view, cx, "the first connection settles", terminals.len());
    // The worker sends a frame's size before it draws that frame.
    let had = terminals.iter().map(|id| host.sizes().of(id));
    let had = had.collect::<Vec<_>>();
    probe.close.store(true, Ordering::Release);
    pump(&view, cx, "the link ends", |this| {
        !this.terminal.live.connected && this.terminal.core.as_ref().is_some_and(|c| c.finished())
    });
    host.sizes().clear();
    connect(&view, cx, host, target());
    settle(&view, cx, "the second connection settles", terminals.len());
    let asked = terminals.iter().map(|id| asked(host, id));
    had.into_iter().zip(asked).collect()
}

#[gpui::test]
fn issue_1276_a_reconnect_asks_a_terminal_for_the_size_it_has(cx: &mut TestAppContext) {
    let host = Host::default();
    let target = || SessionTarget {
        host: "attach-size".into(),
        name: "default".into(),
        focus: Some("t1".into()),
        expected_core_id: None,
        initial_doc_selection: None,
    };
    for (had, asked) in reconnected(cx, &host, target, &["t1"]) {
        assert_ne!(had, (80, 24), "the window is larger than the default");
        assert!(!asked.is_empty(), "attached again");
        assert!(
            asked.iter().all(|size| *size == had),
            "{had:?} took {asked:?}"
        );
    }
}

/// The borders of a split leave less room than one pane has: the size asked
/// for before the first frame must already know them.
#[gpui::test]
fn issue_1276_a_reconnect_reflows_no_pane_of_a_split(cx: &mut TestAppContext) {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3"]);
    document(
        &host,
        include_str!("../../fixtures/herdr-app/tree-three-panes.json"),
    );
    let target = || SessionTarget {
        host: "attach-size".into(),
        name: "default".into(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: Some(InitialDocSelection::Space(THREE.into())),
    };
    for (had, asked) in reconnected(cx, &host, target, &["t1", "t2", "t3"]) {
        assert!(!asked.is_empty(), "attached again");
        assert!(
            asked.iter().all(|size| *size == had),
            "{had:?} took {asked:?}"
        );
    }
}

/// The app opened again knows no size it sent before; it measures its column
/// while the host is dialed. Returns the final size of each of `terminals`
/// and what they were asked for.
fn reopened(
    cx: &mut TestAppContext,
    host: &Host,
    target: SessionTarget,
    terminals: &[&str],
) -> Vec<(Cells, Vec<Cells>)> {
    let name = target.host.clone();
    let dialed = startup_probe::install(&name, "before-attach", true);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, _| this.select_host(&name));
    connect(&view, cx, host, target);
    for _ in 0..3 {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
        });
        cx.run_until_parked();
    }
    assert!(dialed.wait(), "the host answered");
    dialed.release();
    settle(&view, cx, "the first connection settles", terminals.len());
    startup_probe::remove(&name, "before-attach");
    let sizes = terminals.iter();
    sizes
        .map(|id| (host.sizes().of(id), asked(host, id)))
        .collect()
}

/// The report itself: the app is quit and opened again.
#[gpui::test]
fn issue_1276_a_reopened_app_reflows_no_terminal(cx: &mut TestAppContext) {
    let host = Host::default();
    let target = SessionTarget {
        host: "attach-size-reopened".into(),
        name: "default".into(),
        focus: Some("t1".into()),
        expected_core_id: None,
        initial_doc_selection: None,
    };
    for (had, asked) in reopened(cx, &host, target, &["t1"]) {
        assert_ne!(had, (80, 24), "the window is larger than the default");
        assert!(!asked.is_empty(), "attached");
        assert!(
            asked.iter().all(|size| *size == had),
            "{had:?} took {asked:?}"
        );
    }
}

/// The same with a split, whose borders no frame has shown yet.
#[gpui::test]
fn issue_1276_a_reopened_app_reflows_no_pane_of_a_split(cx: &mut TestAppContext) {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t3"]);
    document(
        &host,
        include_str!("../../fixtures/herdr-app/tree-three-panes.json"),
    );
    let target = SessionTarget {
        host: "attach-size-reopened-split".into(),
        name: "default".into(),
        focus: None,
        expected_core_id: None,
        initial_doc_selection: Some(InitialDocSelection::Space(THREE.into())),
    };
    for (had, asked) in reopened(cx, &host, target, &["t1", "t2", "t3"]) {
        assert!(!asked.is_empty(), "attached");
        assert!(
            asked.iter().all(|size| *size == had),
            "{had:?} took {asked:?}"
        );
    }
}

struct Worker {
    session: Session,
    inbox: Arc<Mutex<Live>>,
}

impl Worker {
    fn start(host: &Host, column: Mailbox) -> Self {
        let (backend, _receipts) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        let inbox = Arc::new(Mutex::new(Live::default()));
        let session = Session::start_doc(
            "attach-size-worker".into(),
            1,
            inbox.clone(),
            move || Ok(backend),
            None,
            column,
            DocPlan {
                source: DocSource::Core,
                period: Duration::from_secs(60),
            },
        )
        .unwrap_or_else(|e| panic!("start: {e}"));
        Self { session, inbox }
    }

    fn until(&self, what: &str, done: impl Fn(&Live) -> bool) {
        let deadline = Instant::now() + BOUND;
        while !done(&self.inbox.lock().unwrap_or_else(PoisonError::into_inner)) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A stack of two terminals, drawn one at a time in a 100x30 view that has
/// switched to the second one. The worker stays connected.
fn stack(second: Cells) -> (Host, Worker) {
    let host = Host::default();
    document(
        &host,
        include_str!("../../fixtures/herdr-app/tree-stack.json"),
    );
    host.sizes().set("t1", (100, 30));
    host.sizes().set("t2", second);
    let column = Mailbox::detached();
    column.note_size(cells(100, 30));
    let worker = Worker::start(&host, column);
    worker.until("the stack shows t1", |live| {
        live.connected && live.status.contains("2 pane(s) · active 1")
    });
    assert!(!asked(&host, "t1").is_empty());
    assert!(asked(&host, "t1").iter().all(|size| *size == (100, 30)));
    let hidden = asked(&host, "t2");
    assert!(!hidden.is_empty(), "t2 is attached");
    assert!(hidden.iter().all(|size| *size == second), "{hidden:?}");
    worker
        .session
        .send(Command::Focus(1))
        .unwrap_or_else(|e| panic!("focus: {e}"));
    worker.until("the stack shows t2", |live| {
        live.status.contains("active 2")
            && live.surface.as_ref().is_some_and(|s| s.frame.width == 100)
    });
    // The peer reads the Resize a moment after the frame is composed.
    let deadline = Instant::now() + BOUND;
    while asked(&host, "t2").len() == hidden.len() {
        assert!(Instant::now() < deadline, "t2 is sized when drawn");
        std::thread::sleep(Duration::from_millis(5));
    }
    (host, worker)
}

#[test]
fn issue_1263_switching_a_stack_reflows_neither_terminal() {
    let (host, _worker) = stack((100, 30));
    for id in ["t1", "t2"] {
        let sizes = asked(&host, id);
        assert!(
            sizes.iter().all(|size| *size == (100, 30)),
            "{id} {sizes:?}"
        );
    }
}

/// A stack child another screen shows at its own size keeps it until it is
/// drawn here.
#[test]
fn issue_1263_a_hidden_stack_child_keeps_the_size_it_has() {
    let (host, _worker) = stack((60, 20));
    assert_eq!(asked(&host, "t2").last(), Some(&(100, 30)));
}

/// A view that was never drawn (another host's, connected at launch) takes
/// the measured column, so drawing it changes nothing.
#[test]
fn a_view_never_drawn_attaches_at_the_columns_size() {
    let shared = Mailbox::detached();
    assert_eq!(shared.first_size(), None);
    shared.publish(Some(ColumnMetrics {
        width: 1028.,
        height: 624.,
        cell_width: 10.,
        cell_height: 20.,
        scale: 1.,
        focus_only: false,
        margin: Default::default(),
    }));
    let one = shared.for_connection(None);
    // Less the terminal's 14 pt and 12 pt paddings.
    assert_eq!(one.first_size(), Some(cells(100, 30)));
    one.note_size(cells(90, 28));
    assert_eq!(one.first_size(), Some(cells(90, 28)));
    // Another connection does not take this one's size.
    assert_eq!(
        shared.for_connection(None).first_size(),
        Some(cells(100, 30))
    );
    // Settings › Fonts › Margin: Narrow leaves 4 pt on each side.
    shared.publish(Some(ColumnMetrics {
        width: 1008.,
        height: 608.,
        cell_width: 10.,
        cell_height: 20.,
        scale: 1.,
        focus_only: false,
        margin: crate::input_geometry::TerminalMargin::Narrow,
    }));
    assert_eq!(
        shared.for_connection(None).first_size(),
        Some(cells(100, 30))
    );
}
