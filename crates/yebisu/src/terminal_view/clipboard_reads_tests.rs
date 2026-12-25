//! A program's `?` on the private Herdr 2 peer: answered only when allowed,
//! to the pane that asked, and never from a hidden host, a closed terminal
//! or the background.
use crate::{
    app::Smoke,
    core::Command,
    core_mock::{Host, paste::Probe},
    live::Live,
};
use gpui::{AppLifecyclePhase, ClipboardItem, Entity, TestAppContext, VisualTestContext};
use std::time::{Duration, Instant};

const ASK: &str = "\x1b]52;c;?\x07";
const ANSWER: &str = "\x1b]52;c;aGVsbG8=\x07";

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shown(live: &Live) -> String {
    live.surface
        .iter()
        .flat_map(|s| s.frame.cells.iter().map(|c| c.symbol.as_str()))
        .collect()
}

struct Peer {
    host: Host,
    probe: Probe,
}

impl Peer {
    fn print(&self, terminal: &str, output: &str) {
        self.host
            .history()
            .deliver_fixture(terminal, output.as_bytes());
    }

    fn received(&self) -> Vec<(String, String)> {
        let state = self.probe.lock();
        state
            .inputs
            .iter()
            .map(|(id, bytes)| (id.clone(), String::from_utf8_lossy(bytes).into_owned()))
            .collect()
    }
}

/// A session of two drawn panes, `t3` without the focus, and "hello" on the
/// iPad's clipboard.
fn open(cx: &mut TestAppContext, allowed: bool) -> (Entity<Smoke>, Peer, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (host, probe) = (Host::default(), Probe::default());
    let (backend, _wire) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.on_mac = false;
        this.grace.begin = crate::grace::seams::granted;
        this.clipboard_reads.allowed = allowed;
        this.select_host("reads");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    cx.write_to_clipboard(ClipboardItem::new_string("hello".into()));
    let peer = Peer { host, probe };
    poll_until(&view, cx, "connected", |live| live.surface.is_some());
    view.update(cx, |this, _| this.core_command(Command::Split));
    poll_until(&view, cx, "two panes", |live| {
        live.surface.as_ref().is_some_and(|s| s.panes.len() == 2)
            && live
                .snapshot
                .as_ref()
                .and_then(|s| s.focused_pane_id.as_deref())
                .is_some_and(|id| id != "t3")
    });
    (view, peer, cx)
}

fn poll_until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Live) -> bool,
) {
    until(what, || {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            ready(&this.terminal.live)
        })
    });
}

/// Asks from `t3` and waits until what it printed after the request is drawn.
fn ask(view: &Entity<Smoke>, cx: &mut VisualTestContext, peer: &Peer, mark: &str) {
    peer.print("t3", &format!("{ASK}{mark}"));
    poll_until(view, cx, mark, |live| shown(live).contains(mark));
}

fn answered(view: &Entity<Smoke>, cx: &mut VisualTestContext, peer: &Peer, count: usize) {
    until("the answer", || {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        peer.received().len() >= count
    });
    std::thread::sleep(Duration::from_millis(50));
    let expected = vec![("t3".to_owned(), ANSWER.to_owned()); count];
    assert_eq!(peer.received(), expected);
}

#[gpui::test]
fn issue_373_a_program_reads_the_clipboard_only_when_the_user_allowed_it(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx, false);
    ask(&view, cx, &peer, "FIRST");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(peer.received(), [], "answered without the user's word");
    // The request from before is forgotten, not kept for later.
    view.update(cx, |this, cx| {
        this.clipboard_reads.allowed = true;
        this.poll_terminal(cx);
    });
    peer.print("t3", ASK);
    answered(&view, cx, &peer, 1);
    // A program that goes on asking does not get an answer for each.
    peer.print("t3", &format!("{ASK}{ASK}"));
    ask(&view, cx, &peer, "THIRD");
    std::thread::sleep(super::APART);
    view.update(cx, |this, cx| this.poll_terminal(cx));
    peer.print("t3", ASK);
    answered(&view, cx, &peer, 2);
    // The primary selection is not the iPad's clipboard.
    std::thread::sleep(super::APART);
    peer.print("t3", "\x1b]52;p;?\x07PRIMARY");
    poll_until(&view, cx, "the output after it", |live| {
        shown(live).contains("PRIMARY")
    });
    answered(&view, cx, &peer, 2);
}

#[gpui::test]
fn issue_373_a_hidden_host_a_closed_terminal_and_the_background_get_nothing(
    cx: &mut TestAppContext,
) {
    let (view, peer, cx) = open(cx, true);
    view.update(cx, |this, _| this.terminal.open = false);
    ask(&view, cx, &peer, "CLOSED");
    view.update(cx, |this, _| this.terminal.open = true);
    view.update(cx, |this, cx| this.poll_terminal(cx));

    view.update(cx, |this, _| this.select_host("elsewhere"));
    peer.print("t3", &format!("{ASK}HIDDEN"));
    until("hidden output", || {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            let hidden = this.board.hidden_core.get("reads");
            hidden.is_some_and(|hidden| shown(&hidden.live).contains("HIDDEN"))
        })
    });
    view.update(cx, |this, cx| {
        this.select_host_kind("reads", crate::shell::HerdrKind::Herdr2);
        this.terminal.open = true;
        this.poll_terminal(cx);
    });

    view.update(cx, |this, cx| {
        this.lifecycle(AppLifecyclePhase::Inactive, cx);
        this.lifecycle(AppLifecyclePhase::Background, cx);
    });
    ask(&view, cx, &peer, "AWAY");
    peer.print("t3", ASK);
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    until("a request nobody took", || {
        let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
        !live.clipboard_asks.is_empty()
    });
    view.update(cx, |this, cx| {
        this.lifecycle(AppLifecyclePhase::Foreground, cx);
        this.lifecycle(AppLifecyclePhase::Active, cx);
        this.poll_terminal(cx);
    });
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(peer.received(), []);
    peer.print("t3", ASK);
    answered(&view, cx, &peer, 1);
}

/// Polls until the request printed before has had time to be answered.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn issue_373_only_a_pane_on_screen_with_nothing_over_it_is_answered(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx, true);
    // Zoom draws the focused pane alone; `t3` is attached and not seen.
    view.update(cx, |this, _| this.core_command(Command::ToggleZoom));
    let panes = |live: &Live| live.surface.as_ref().map(|s| s.panes.len());
    poll_until(&view, cx, "zoomed", |live| panes(live) == Some(1));
    peer.print("t3", ASK);
    settle(&view, cx);
    assert_eq!(peer.received(), [], "a pane behind the zoomed one");
    view.update(cx, |this, _| this.core_command(Command::ToggleZoom));
    poll_until(&view, cx, "both panes", |live| panes(live) == Some(2));

    view.update(cx, |this, _| this.settings_modal = true);
    ask(&view, cx, &peer, "COVERED");
    settle(&view, cx);
    assert_eq!(peer.received(), [], "under a sheet");
    view.update(cx, |this, _| this.settings_modal = false);
    settle(&view, cx);
    assert_eq!(peer.received(), [], "kept for later");
    peer.print("t3", ASK);
    answered(&view, cx, &peer, 1);
}

/// The Inbox opened from the rail lies over the terminal without a sheet's
/// hold on the keys.
#[gpui::test]
fn issue_373_a_pane_under_the_inbox_is_not_answered(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx, true);
    cx.simulate_resize(gpui::size(gpui::px(420.), gpui::px(900.)));
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        this.open_inbox_from_rail(cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.inbox_drawer_open()));
    // A narrow window draws the focused pane alone.
    let pane = view.read_with(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone())
    });
    let pane = pane.unwrap_or_else(|| panic!("no pane"));
    peer.print(&pane, &format!("{ASK}INBOX"));
    poll_until(&view, cx, "the output under the Inbox", |live| {
        shown(live).contains("INBOX")
    });
    settle(&view, cx);
    assert_eq!(peer.received(), [], "under the Inbox");
    view.update(cx, |this, cx| {
        this.close_list_over_terminal();
        cx.notify();
    });
    std::thread::sleep(super::APART);
    peer.print(&pane, ASK);
    until("the answer", || {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        !peer.received().is_empty()
    });
    assert_eq!(peer.received(), [(pane, ANSWER.to_owned())]);
}

/// The app switcher over an iPad app, and another app before a Mac's window
/// or that window minimised: what is copied there is not the program's.
#[gpui::test]
fn issue_373_an_app_that_is_not_in_use_answers_nothing(cx: &mut TestAppContext) {
    for (on_mac, minimised) in [(false, false), (true, false), (true, true)] {
        let (view, peer, cx) = open(cx, true);
        view.update(cx, |this, cx| {
            this.on_mac = on_mac;
            this.lifecycle(AppLifecyclePhase::Inactive, cx);
            if minimised {
                this.lifecycle(AppLifecyclePhase::Background, cx);
            }
        });
        ask(&view, cx, &peer, "IDLE");
        settle(&view, cx);
        assert_eq!(peer.received(), [], "mac {on_mac}, minimised {minimised}");
        // One nobody took meanwhile is not answered on the return.
        peer.print("t3", ASK);
        let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
        until("a request nobody took", || {
            let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            !live.clipboard_asks.is_empty()
        });
        view.update(cx, |this, cx| {
            this.lifecycle(AppLifecyclePhase::Foreground, cx);
            this.lifecycle(AppLifecyclePhase::Active, cx);
        });
        settle(&view, cx);
        assert_eq!(peer.received(), [], "mac {on_mac}: answered on the return");
        peer.print("t3", ASK);
        answered(&view, cx, &peer, 1);
    }
}

/// A clipboard too long to answer with is not read for every request.
#[gpui::test]
fn issue_373_requests_for_a_huge_clipboard_are_spaced_too(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx, true);
    let huge = "x".repeat(super::MAX_TEXT_BYTES + 1);
    cx.write_to_clipboard(ClipboardItem::new_string(huge));
    ask(&view, cx, &peer, "HUGE");
    settle(&view, cx);
    assert_eq!(peer.received(), []);
    view.read_with(cx, |this, _| {
        assert!(
            this.clipboard_reads.last.is_some(),
            "the next one reads again"
        );
    });
}
