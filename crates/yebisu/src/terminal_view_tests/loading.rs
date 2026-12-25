//! A pane whose content is on its way says so (App Store review
//! 14751665083: a rival's view of Codex stayed empty without a word).
use crate::{
    app::Smoke,
    mock_peer,
    terminal_view::loading::{NOTICE_AFTER, RELOAD_AFTER},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use sheprd_client::{
    ClientEvent,
    protocol::{ClientMessage, ClientShellSnapshot},
};
use std::{
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

const BOUND: Duration = Duration::from_secs(5);
const CODEX: &str = "w1:p2";

fn pump(view: &Entity<Smoke>, cx: &mut VisualTestContext, what: &str, done: fn(&Smoke) -> bool) {
    let deadline = Instant::now() + BOUND;
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        done(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn shown(this: &Smoke) -> bool {
    this.terminal.live.connected && this.terminal.coherent_frame().is_some()
}

/// A connected Herdr 1 view with its frame drawn.
fn connected(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    Receiver<ClientMessage>,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let (client, wire) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("loading");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    pump(&view, cx, "the first frame", shown);
    (view, cx, wire)
}

fn apply(view: &Entity<Smoke>, cx: &mut VisualTestContext, event: ClientEvent) {
    view.update(cx, |this, cx| {
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.apply(event),
            Err(_) => panic!("inbox"),
        }
        this.poll_terminal(cx);
    });
    cx.run_until_parked();
}

/// The host moves the focus to the pane `name`; its content does not come.
/// Returns the revision of the snapshot.
fn focus_moves(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) -> u64 {
    let snapshot = view.read_with(cx, |this, _| {
        let Some(shown) = this.terminal.live.snapshot.as_deref() else {
            panic!("snapshot");
        };
        let mut next: ClientShellSnapshot = shown.clone();
        next.revision += 1;
        let Some(mut pane) = next.panes.first().cloned() else {
            panic!("a pane");
        };
        for pane in &mut next.panes {
            pane.focused = false;
        }
        pane.pane_id = CODEX.into();
        pane.label = Some(name.into());
        pane.focused = true;
        next.panes.push(pane);
        next.focused_pane_id = Some(CODEX.into());
        next
    });
    let revision = snapshot.revision;
    apply(view, cx, ClientEvent::Snapshot(Arc::new(snapshot)));
    revision
}

/// The next poll, `waited` after the wait began.
fn wait(view: &Entity<Smoke>, cx: &mut VisualTestContext, waited: Duration) {
    view.update(cx, |this, cx| {
        this.poll_loading(Instant::now() + waited, cx)
    });
    cx.run_until_parked();
}

#[gpui::test]
fn review_14751665083_a_pane_without_content_says_it_is_loading(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    assert!(cx.debug_bounds("terminal-loading").is_none());
    let revision = focus_moves(&view, cx, "codex\u{7}\n review");
    view.read_with(cx, |this, _| {
        assert!(this.terminal.live.connected, "the link is up");
        assert!(this.terminal.coherent_frame().is_none(), "nothing to draw");
        // The pane's name is the host's text: no control characters.
        assert_eq!(
            this.terminal.waiting_name().as_deref(),
            Some("codex   review")
        );
    });
    assert!(
        cx.debug_bounds("terminal-loading").is_none(),
        "a switch drawn at once flashes no notice"
    );
    wait(&view, cx, NOTICE_AFTER);
    let area = cx
        .debug_bounds("terminal-input")
        .unwrap_or_else(|| panic!("terminal"));
    let notice = cx
        .debug_bounds("terminal-loading")
        .unwrap_or_else(|| panic!("an empty pane says nothing"));
    assert!(area.contains(&notice.origin) && area.contains(&notice.bottom_right()));
    assert!(cx.debug_bounds("terminal-reload").is_none(), "not yet");
    // The content comes: the notice goes with the frame that draws it.
    let mut surface = mock_peer::surface(revision);
    surface.surface_revision = 2;
    for pane in &mut surface.panes {
        pane.pane_id = CODEX.into();
    }
    apply(&view, cx, ClientEvent::Surface(Arc::new(surface)));
    assert!(view.read_with(cx, |this, _| shown(this)));
    assert!(cx.debug_bounds("terminal-loading").is_none(), "it stayed");
}

/// A server that answered but has not said which panes it has.
#[gpui::test]
fn review_14751665083_a_connection_without_panes_says_it_is_loading(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    view.update(cx, |this, _| {
        this.terminal.live.snapshot = None;
        this.terminal.live.surface = None;
    });
    wait(&view, cx, Duration::ZERO);
    wait(&view, cx, RELOAD_AFTER);
    assert!(cx.debug_bounds("terminal-loading").is_some(), "no word");
    assert!(cx.debug_bounds("terminal-reload").is_some(), "no way out");
    // Herdr 2 without a tab says so itself.
    view.update(cx, |this, _| this.terminal.core_mode = true);
    wait(&view, cx, RELOAD_AFTER);
    assert!(cx.debug_bounds("terminal-loading").is_none());
}

#[gpui::test]
fn review_14751665083_a_long_wait_offers_a_reload(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    focus_moves(&view, cx, "codex");
    wait(&view, cx, RELOAD_AFTER);
    let reload = cx
        .debug_bounds("terminal-reload")
        .unwrap_or_else(|| panic!("no way out of an empty pane"));
    let (client, _next) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    let before = view.update(cx, |this, _| {
        this.terminal.test_client = Some(client);
        this.terminal.link.generation
    });
    while wire.try_recv().is_ok() {}
    cx.simulate_click(reload.center(), Modifiers::none());
    pump(&view, cx, "the host answers again", shown);
    view.read_with(cx, |this, _| {
        assert!(this.terminal.link.generation > before, "dialed again");
        assert!(this.terminal.test_client.is_none());
    });
    assert!(cx.debug_bounds("terminal-loading").is_none());
    let sent = wire
        .try_iter()
        .filter(|message| matches!(message, ClientMessage::ClientShellPaneInput { .. }));
    assert_eq!(sent.count(), 0, "the tap reached a program");
}

/// Offline and connecting have words of their own.
/// A Herdr 2 pane that waits for its frame is in a tab: the notice is the only
/// thing the empty terminal says.
#[gpui::test]
fn a_pane_that_is_loading_is_not_called_a_missing_tab(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    focus_moves(&view, cx, "codex");
    view.update(cx, |this, _| {
        this.terminal.core_mode = true;
        assert!(this.terminal.waiting_name().is_some());
        assert!(!this.terminal.retains_frame(), "nothing to draw");
        assert_eq!(this.terminal_empty_state(), None);
    });
}

#[gpui::test]
fn a_view_that_is_not_connected_is_not_loading(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    focus_moves(&view, cx, "codex");
    apply(
        &view,
        cx,
        ClientEvent::Disconnected {
            reason: "gone".into(),
            ssh: None,
        },
    );
    wait(&view, cx, RELOAD_AFTER);
    assert!(cx.debug_bounds("terminal-loading").is_none());
}
