//! A program's copy on Herdr 2, from the private peer's output to the iPad's
//! pasteboard.
use crate::{
    app::Smoke,
    core::Command,
    core_mock::{Host, paste::Probe},
    live::Live,
};
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use sheprd_core_client::CoreBackend;
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

/// The terminal a fresh session opens on the private peer is `t3`.
type Wire = Receiver<(u32, Vec<u8>)>;

pub(super) struct Peer {
    host: Host,
    pub(super) probe: Probe,
    wire: Wire,
}

impl Peer {
    pub(super) fn print(&self, terminal: &str, output: &str) {
        self.host
            .history()
            .deliver_fixture(terminal, output.as_bytes());
    }
}

fn dial(host: &Host, probe: &Probe) -> (CoreBackend, Wire) {
    host.with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"))
}

pub(super) fn open(cx: &mut TestAppContext) -> (Entity<Smoke>, Peer, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (host, probe) = (Host::default(), Probe::default());
    let (backend, wire) = dial(&host, &probe);
    view.update(cx, |this, cx| {
        this.select_host("copy-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let peer = Peer { host, probe, wire };
    wait(&view, cx, "connected", |live| live.surface.is_some());
    put(cx, "mine");
    (view, peer, cx)
}

pub(super) fn put(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
}

pub(super) fn pasteboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

pub(super) fn text(live: &Live) -> String {
    live.surface
        .as_ref()
        .map(|s| s.frame.cells.iter().map(|c| c.symbol.as_str()).collect())
        .unwrap_or_default()
}

pub(super) fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn wait(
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

/// Polls until the pasteboard reads `expected`.
pub(super) fn copied(view: &Entity<Smoke>, cx: &mut VisualTestContext, expected: &str) {
    until(expected, || {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        pasteboard(cx).as_deref() == Some(expected)
    });
}

pub(super) fn send(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command) {
    view.update(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("no session"))
            .send(command)
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
}

fn panes(live: &Live) -> usize {
    live.surface.as_ref().map_or(0, |s| s.panes.len())
}

#[gpui::test]
fn a_program_copy_reaches_the_pasteboard_and_a_read_gets_no_answer(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    // Cut inside the escape, and with nothing drawn that could carry it.
    peer.print("t3", "\x1b]52;c;aGVs");
    peer.print("t3", "bG8=\x07");
    copied(&view, cx, "hello");
    while peer.wire.try_recv().is_ok() {}
    // A read, a clear and a write to the primary buffer change nothing.
    peer.print("t3", "\x1b]52;c;?\x07\x1b]52;c;\x07\x1b]52;p;bm8=\x07MARK");
    wait(&view, cx, "the output after them", |live| {
        text(live).contains("MARK")
    });
    assert_eq!(pasteboard(cx).as_deref(), Some("hello"));
    assert!(peer.wire.try_recv().is_err(), "a read was answered");
    // Two together: the last one stays, as on any clipboard.
    peer.print("t3", "\x1b]52;c;b25l\x07\x1b]52;c;dHdv\x1b\\");
    copied(&view, cx, "two");
}

#[gpui::test]
fn any_pane_of_the_drawn_tab_copies_even_as_its_program_ends(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    send(&view, cx, Command::Split);
    wait(&view, cx, "two panes", |live| panes(live) == 2);
    // The pane beside the focused one; both programs end right after.
    peer.print("t3", "\x1b]52;c;aGVsbG8=\x07");
    peer.probe
        .end
        .store(true, std::sync::atomic::Ordering::Release);
    copied(&view, cx, "hello");
}

#[gpui::test]
fn a_tab_return_and_a_reconnect_repeat_no_copy(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    peer.print("t3", "FIRST\x1b]52;c;aGVsbG8=\x07");
    copied(&view, cx, "hello");
    put(cx, "mine");
    let shows = |terminal: &'static str| {
        move |live: &Live| {
            live.snapshot
                .as_ref()
                .is_some_and(|s| s.focused_pane_id.as_deref() == Some(terminal))
        }
    };
    send(&view, cx, Command::FocusAddress("t2".into()));
    wait(&view, cx, "the other tab", shows("t2"));
    // No longer the drawn tab's.
    peer.print("t3", "\x1b]52;c;b2xk\x07");
    send(&view, cx, Command::FocusAddress("t3".into()));
    wait(&view, cx, "the first tab", shows("t3"));
    peer.print("t3", "BACK");
    wait(&view, cx, "live output", |live| text(live).contains("BACK"));
    assert_eq!(pasteboard(cx).as_deref(), Some("mine"));
    let (backend, _wire) = dial(&peer.host, &peer.probe);
    view.update(cx, |this, cx| {
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, "reconnected", |live| live.surface.is_some());
    send(&view, cx, Command::FocusAddress("t3".into()));
    wait(&view, cx, "the same terminal", shows("t3"));
    assert_eq!(pasteboard(cx).as_deref(), Some("mine"));
    // The new connection's copies work.
    peer.print("t3", "\x1b]52;c;bmV3\x07");
    copied(&view, cx, "new");
}

#[gpui::test]
fn a_hidden_host_and_a_closed_terminal_never_copy(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    view.update(cx, |this, _| this.terminal.open = false);
    peer.print("t3", "\x1b]52;c;b2xk\x07CLOSED");
    wait(&view, cx, "closed output", |live| {
        text(live).contains("CLOSED")
    });
    view.update(cx, |this, _| this.terminal.open = true);
    view.update(cx, |this, cx| this.poll_terminal(cx));
    assert_eq!(pasteboard(cx).as_deref(), Some("mine"));

    view.update(cx, |this, _| this.select_host("elsewhere"));
    peer.print("t3", "\x1b]52;c;b2xk\x07HIDDEN");
    until("hidden output", || {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.board
                .hidden_core
                .get("copy-core")
                .is_some_and(|hidden| text(&hidden.live).contains("HIDDEN"))
        })
    });
    view.update(cx, |this, cx| {
        this.select_host_kind("copy-core", crate::shell::HerdrKind::Herdr2);
        this.terminal.open = true;
        this.poll_terminal(cx);
    });
    assert_eq!(pasteboard(cx).as_deref(), Some("mine"));
    peer.print("t3", "\x1b]52;c;bmV3\x07");
    copied(&view, cx, "new");
}

#[gpui::test]
fn a_copy_not_yet_taken_survives_newer_views(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    let inbox = view.update(cx, |this, _| this.terminal.link.inbox.clone());
    let waiting = |ready: &dyn Fn(&Live) -> bool| {
        until("the worker's mailbox", || {
            ready(&inbox.lock().unwrap_or_else(|e| e.into_inner()))
        });
    };
    peer.print("t3", "\x1b]52;c;aGVsbG8=\x07");
    waiting(&|live| !live.clipboard.is_empty());
    peer.print("t3", "LATER");
    waiting(&|live| text(live).contains("LATER"));
    copied(&view, cx, "hello");
}

/// Option and a click ask it of the program with the keys
/// (`terminal_view/caret_click.rs`), not of the one beside it.
#[gpui::test]
fn only_the_pane_with_the_keys_says_that_it_is_full_screen(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    send(&view, cx, Command::Split);
    wait(&view, cx, "two panes", |live| panes(live) == 2);
    peer.print("t3", "\x1b[?1049hEDITOR");
    wait(&view, cx, "the editor", |live| {
        text(live).contains("EDITOR")
    });
    assert!(!view.read_with(cx, |this, _| this.terminal.live.alternate_screen));
    send(&view, cx, Command::FocusAddress("t3".into()));
    wait(&view, cx, "the keys there", |live| live.alternate_screen);
}
