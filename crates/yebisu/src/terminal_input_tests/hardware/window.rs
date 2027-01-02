//! A window with a focused, painted terminal on a recording peer, and events
//! sent through the window as the platform sends them.
use crate::{app::Smoke, discard_recovery_tests as wire, mock_peer};
use gpui::{
    DispatchEventResult, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke,
    PlatformInput, TestAppContext, VisualTestContext,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

pub(super) type Herdr2Wire = Receiver<(u32, Vec<u8>)>;

fn open(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    (view, cx)
}

fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wire::wait_frame(view, cx, wire::has_destination);
    cx.update(|window, cx| view.update(cx, |this, cx| wire::prepare(this, window, cx)));
    cx.run_until_parked();
}

pub(super) fn herdr1(
    cx: &mut TestAppContext,
    report_all: bool,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    Receiver<ClientMessage>,
) {
    let (view, cx) = open(cx);
    let (client, receipts) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("Herdr 1 peer: {e}"));
    view.update(cx, |this, _| wire::install(this, client));
    wire::wait_frame(&view, cx, wire::has_destination);
    view.update(cx, |this, _| {
        this.terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keyboard_report_all = report_all;
    });
    focus(&view, cx);
    (view, cx, receipts)
}

pub(super) fn herdr2(
    cx: &mut TestAppContext,
    report_all: bool,
) -> (Entity<Smoke>, &mut VisualTestContext, Herdr2Wire) {
    let (view, cx) = open(cx);
    let (backend, receipts) =
        crate::core_mock::recorded(report_all).unwrap_or_else(|e| panic!("Herdr 2 peer: {e}"));
    view.update(cx, |this, cx| {
        // A name of its own: what other tests closed on a host of theirs could
        // be reopened here, as the whole app keeps it (`core/closed.rs`).
        this.select_host("hardware-keys");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wire::wait_frame(&view, cx, |this| {
        wire::has_destination(this) && this.terminal.live.keyboard_report_all == report_all
    });
    focus(&view, cx);
    (view, cx, receipts)
}

/// A key as UIKit reports it: its name, and the text it would type.
pub(super) fn keystroke(name: &'static str, text: Option<&str>) -> Keystroke {
    let mut keystroke = Keystroke::parse(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    keystroke.key_char = text.map(str::to_owned);
    keystroke
}

/// A hardware press. A first press the window does not take types its text,
/// as UIKit's `insertText:` does. Returns whether the press was taken.
pub(super) fn press(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    keystroke: Keystroke,
    held: bool,
) -> bool {
    let text = keystroke.key_char.clone();
    let result = send(
        cx,
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke,
            is_held: held,
            prefer_character_input: false,
        }),
    );
    if result.propagate
        && let Some(text) = text
    {
        commit(view, cx, &text);
    }
    cx.run_until_parked();
    !result.propagate
}

pub(super) fn lift(cx: &mut VisualTestContext, keystroke: Keystroke) {
    send(cx, PlatformInput::KeyUp(KeyUpEvent { keystroke }));
    cx.run_until_parked();
}

fn send(cx: &mut VisualTestContext, event: PlatformInput) -> DispatchEventResult {
    cx.update(|window, cx| window.dispatch_event(event, cx))
}

/// `insertText:` with no key press: an input method's commit.
pub(super) fn commit(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_text_in_range(None, text, window, cx);
        });
    });
    cx.run_until_parked();
}

/// `setMarkedText:`: an input method's composition so far.
pub(super) fn mark(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.replace_and_mark_text_in_range(None, text, None, window, cx);
        });
    });
    cx.run_until_parked();
}

/// Every input the Herdr 1 pane received until now.
pub(super) fn events(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    receipts: &Receiver<ClientMessage>,
) -> Vec<ClientPaneInputEvent> {
    wire::wait_update(view, cx, "the input did not leave", |this| {
        wire::try_sentinel(this, "w1:p1")
    });
    wire::receive(receipts, "w1:p1")
}

/// Every byte the Herdr 2 terminal received until now.
pub(super) fn bytes(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    receipts: &Herdr2Wire,
) -> Vec<u8> {
    const END: &[u8] = b"-END-";
    commit(view, cx, "-END-");
    let mut received = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !received.ends_with(END) {
        // A send held for the surface size leaves on a later poll, which may
        // not be the next one.
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            this.flush_terminal();
        });
        let (channel, chunk) = match receipts.recv_timeout(Duration::from_millis(50)) {
            Ok(sent) => sent,
            Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
            Err(e) => panic!("wire: {e}, {received:?}"),
        };
        assert_eq!(channel, 1);
        received.extend(chunk);
    }
    received.truncate(received.len() - END.len());
    received
}

pub(super) fn text(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::TextCommit(text.into())
}
