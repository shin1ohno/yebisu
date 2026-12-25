//! What a person types or scrolls is drawn when it arrives, not at the next
//! 33 ms poll. Every wait here is for a reader's thread, in real time, while
//! the application's clock stands still: output that needs the poll never
//! comes, however long the test waits.
use super::*;
use crate::{core::Command, core_mock, mock_peer, terminal_view::TerminalView};
use gpui::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchPhase,
    VisualTestContext, point, px, size,
};
use sheprd_client::{
    ClientEvent, ConnectOptions,
    protocol::{
        ClientMessage, ClientPaneInputEvent, ClientSurfaceSize, SemanticNotification,
        SemanticNotificationKind, ServerMessage,
    },
};
use std::{sync::mpsc, time::Instant};

const POLL: Duration = Duration::from_millis(33);
const BOUND: Duration = Duration::from_secs(10);

/// A drawn window whose shown terminal rings.
fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, _| this.output.in_tests = true);
    (view, cx)
}

fn pass(cx: &mut VisualTestContext, time: Duration) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

fn frames(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u64 {
    view.read_with(cx, |this, _| this.find_handoff.frames)
}

/// Polls until `ready` holds and then until nothing has drawn for a while.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext, ready: impl Fn(&Smoke) -> bool) {
    let deadline = Instant::now() + BOUND;
    let mut quiet = 0;
    while quiet < 20 {
        assert!(Instant::now() < deadline, "the window does not settle");
        let before = frames(view, cx);
        pass(cx, POLL);
        std::thread::sleep(Duration::from_millis(5));
        let rests = frames(view, cx) == before && view.read_with(cx, |this, _| ready(this));
        quiet = if rests { quiet + 1 } else { 0 };
    }
    // The listener waits for a ring again, not for its last take's frame.
    pass(cx, FRAME);
}

/// Waits in real time only; the application's clock does not move.
fn arrives(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    ready: impl Fn(&Smoke) -> bool,
) -> bool {
    let deadline = Instant::now() + BOUND;
    while Instant::now() < deadline {
        cx.run_until_parked();
        if view.read_with(cx, |this, _| ready(this)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

fn revision(terminal: &TerminalView) -> Option<u64> {
    let surface = terminal.live.surface.as_ref()?;
    Some(surface.surface_revision)
}

/// The revision in `terminal`'s mailbox, taken or not.
fn stored(terminal: &TerminalView) -> Option<u64> {
    let live = terminal.link.inbox.lock().ok()?;
    Some(live.surface.as_ref()?.surface_revision)
}

type Receipts = mpsc::Receiver<ClientMessage>;

fn herdr1(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) -> Receipts {
    let (client, receipts) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(host);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
        cx.notify();
    });
    settle(view, cx, |this| this.terminal.live.surface.is_some());
    receipts
}

/// Has the peer of `terminal` publish a frame, `cols` wide so that it is a
/// new one, through the reader's own thread.
fn publish(terminal: &TerminalView, cols: u16) {
    let (Some(handle), Some(snapshot)) = (&terminal.link.handle, &terminal.live.snapshot) else {
        panic!("connected");
    };
    let options = ConnectOptions {
        surface_size: ClientSurfaceSize { cols, rows: 30 },
        ..ConnectOptions::default()
    };
    handle
        .resize(&snapshot.boot_id, options)
        .unwrap_or_else(|e| panic!("resize: {e}"));
}

/// A Herdr 2 space with 100 lines printed, at the bottom.
fn herdr2(view: &Entity<Smoke>, cx: &mut VisualTestContext, host: &str) {
    let (backend, _wire) = core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host(host);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    settle(view, cx, |this| this.terminal.input.ready);
    type_text(view, cx, &"history\r\n".repeat(100));
    settle(view, cx, |this| {
        let surface = this.terminal.live.surface.as_ref();
        surface
            .and_then(|surface| surface.panes.first()?.scroll)
            .is_some_and(|scroll| {
                scroll.offset_from_bottom == 0
                    && scroll.max_offset_from_bottom + scroll.viewport_rows > 100
            })
    });
}

/// Types into the mock core, which echoes.
fn type_text(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update(cx, |this, _| {
        let terminal = &this.terminal;
        let destination =
            crate::terminal_input::destination(&terminal.live, terminal.link.generation)
                .unwrap_or_else(|| panic!("destination"));
        let event = ClientPaneInputEvent::TextCommit(text.into());
        let core = terminal.core.as_ref().unwrap_or_else(|| panic!("core"));
        core.send(Command::Input(destination, event))
            .unwrap_or_else(|e| panic!("type: {e}"));
    });
}

fn screen(this: &Smoke) -> String {
    let surface = this.terminal.live.surface.as_ref();
    surface.map_or_else(String::new, |surface| {
        let cells = surface.frame.cells.iter();
        cells.map(|cell| cell.symbol.as_str()).collect()
    })
}

#[gpui::test]
fn issue_699_output_of_the_shown_terminal_waits_for_no_poll(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _peer = herdr1(&view, cx, "A");
    let (before, drawn) = view.read_with(cx, |this, _| {
        publish(&this.terminal, 61);
        (revision(&this.terminal), this.find_handoff.frames)
    });
    assert!(
        arrives(&view, cx, |this| revision(&this.terminal) > before),
        "the frame waits in the mailbox for the poll"
    );
    assert!(frames(&view, cx) > drawn, "and it is drawn");
}

#[gpui::test]
fn issue_794_only_the_shown_terminal_leaves_the_30_hz_poll(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _a = herdr1(&view, cx, "A");
    let _b = herdr1(&view, cx, "B");
    // The hidden host's update is stored and stays there for the poll.
    let before = view.read_with(cx, |this, _| {
        let hidden = &this.board.hidden["A"];
        assert!(!hidden.link.output.shown());
        publish(hidden, 61);
        revision(hidden)
    });
    let in_mailbox = arrives(&view, cx, |this| stored(&this.board.hidden["A"]) > before);
    assert!(in_mailbox, "the reader stored it");
    let shown = view.read_with(cx, |this, _| {
        publish(&this.terminal, 62);
        revision(&this.terminal)
    });
    assert!(
        arrives(&view, cx, |this| revision(&this.terminal) > shown),
        "the shown terminal's frame"
    );
    let hidden = |this: &Smoke| revision(&this.board.hidden["A"]);
    assert_eq!(view.read_with(cx, |this, _| hidden(this)), before);
    pass(cx, POLL);
    assert!(view.read_with(cx, |this, _| hidden(this)) > before);

    // A burst is drawn once a display frame, not once a message.
    settle(&view, cx, |_| true);
    let quiet = frames(&view, cx);
    let burst = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        for _ in 0..20 {
            view.read_with(cx, |this, _| {
                if let Ok(mut live) = this.terminal.link.inbox.lock() {
                    live.dirty = true;
                }
                this.terminal.link.output.stored();
            });
            cx.run_until_parked();
        }
    };
    burst(&view, cx);
    assert_eq!(frames(&view, cx), quiet + 1, "the first at once");
    pass(cx, FRAME);
    assert_eq!(frames(&view, cx), quiet + 2, "the rest together");
}

#[gpui::test]
fn issue_1737_a_scrolled_herdr2_frame_waits_for_no_poll(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    herdr2(&view, cx, "issue-1737");
    let at = view.read_with(cx, |this, _| {
        let geometry = this.terminal.geometry;
        let row = geometry.cell_height;
        (geometry.grid.origin + point(px(20.), px(5. * row)), row)
    });
    cx.simulate_event(ScrollEvent {
        position: at.0,
        delta: ScrollDelta::Pixels(point(px(0.), px(3. * at.1))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Started,
        source: ScrollSource::Touch,
    });
    assert!(
        arrives(&view, cx, |this| {
            let surface = this.terminal.live.surface.as_ref();
            surface
                .and_then(|surface| surface.panes.first()?.scroll)
                .is_some_and(|scroll| scroll.offset_from_bottom == 3)
        }),
        "the scrolled frame waits in the mailbox for the poll"
    );
}

#[gpui::test]
fn review_14829732830_a_typed_key_is_drawn_when_its_echo_arrives(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    herdr2(&view, cx, "review-14829732830");
    let drawn = frames(&view, cx);
    type_text(&view, cx, "echoed");
    assert!(
        arrives(&view, cx, |this| screen(this).contains("echoed")),
        "the echo waits in the mailbox for the poll"
    );
    assert!(frames(&view, cx) > drawn);
}

/// Another app is in front: its window keeps the poll's pace.
#[gpui::test]
fn issue_794_an_inactive_window_keeps_to_the_poll(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _peer = herdr1(&view, cx, "A");
    assert!(view.read_with(cx, |this, _| this.terminal.link.output.shown()));
    cx.deactivate_window();
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.terminal.link.output.shown()));
}

/// The app leaves the screen and draws no more frame: nothing wakes it.
#[gpui::test]
fn issue_794_a_window_that_leaves_the_screen_is_not_woken(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _peer = herdr1(&view, cx, "A");
    view.update(cx, |this, cx| {
        assert!(this.terminal.link.output.shown());
        this.lifecycle(gpui::AppLifecyclePhase::Inactive, cx);
        assert!(!this.terminal.link.output.shown());
    });
}

/// The same when another host is shown before the next poll.
#[gpui::test]
fn a_notification_taken_before_its_host_is_hidden_is_kept(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _peer = herdr1(&view, cx, "A");
    view.update(cx, |this, cx| {
        let store = |terminal: &TerminalView, asks: bool| {
            let mut live = terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| panic!("inbox: {e}"));
            if asks {
                live.apply(asking());
            }
            live.dirty = true;
        };
        store(&this.terminal, true);
        this.take_shown_output(cx);
        assert_eq!(this.terminal.live.notifications.pending.len(), 1);
        this.select_host("B");
        store(&this.board.hidden["A"], false);
        this.poll_terminal(cx);
        let hidden = &this.board.hidden["A"];
        assert!(!hidden.link.inbox.lock().is_ok_and(|live| live.dirty));
        assert_eq!(hidden.live.notifications.pending.len(), 1, "lost");
    });
}

fn asking() -> ClientEvent {
    ClientEvent::Message(ServerMessage::SemanticNotification(SemanticNotification {
        kind: SemanticNotificationKind::NeedsAttention,
        title: "asks".into(),
        body: None,
        sound: None,
        agent: None,
        workspace_id: None,
        tab_id: None,
        pane_id: Some("w1:p1".into()),
        position: None,
    }))
}

/// Notifications are collected with the poll: output taken in between must
/// not carry one away.
#[gpui::test]
fn a_notification_taken_between_two_polls_waits_for_the_next(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let _peer = herdr1(&view, cx, "A");
    for notification in [Some(asking()), None] {
        view.read_with(cx, |this, _| {
            let link = &this.terminal.link;
            let mut live = link.inbox.lock().unwrap_or_else(|e| panic!("inbox: {e}"));
            if let Some(notification) = notification {
                live.apply(notification);
            }
            live.dirty = true;
            drop(live);
            link.output.stored();
        });
        pass(cx, FRAME);
        view.read_with(cx, |this, _| {
            let inbox = this.terminal.link.inbox.lock();
            assert!(inbox.is_ok_and(|live| !live.dirty), "taken before the poll");
            assert_eq!(this.terminal.live.notifications.pending.len(), 1);
        });
    }
    pass(cx, POLL);
    view.read_with(cx, |this, _| {
        assert!(this.terminal.live.notifications.pending.is_empty());
    });
}
