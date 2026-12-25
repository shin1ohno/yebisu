//! A window with a terminal on a private peer, and what the peer received.
use super::super::*;
use crate::{core_mock, mock_peer};
use gpui::{
    EntityInputHandler, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, px,
    size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    cell::Cell,
    sync::mpsc,
    time::{Duration, Instant},
};

pub(super) enum Wire {
    Legacy(mpsc::Receiver<ClientMessage>),
    Core(core_mock::paste::Probe),
}

pub(super) struct Peer {
    pub(super) wire: Wire,
    seen: Cell<usize>,
}

impl Peer {
    pub(super) fn new(wire: Wire) -> Self {
        Self {
            wire,
            seen: Cell::new(0),
        }
    }

    /// The input since the last call: `paste:`, `key:` or `text:`.
    pub(super) fn received(&self, view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
        for _ in 0..8 {
            tick(view, cx);
        }
        self.drain()
    }

    /// Waits for `count` inputs, then for a moment in which no more come.
    ///
    /// The app's clock does not run ahead of the real one here. The threads of
    /// the upload and the connection live in real time: on a busy machine the
    /// message would else be too late before they had their turn.
    pub(super) fn wait(
        &self,
        view: &Entity<Smoke>,
        cx: &mut VisualTestContext,
        count: usize,
    ) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut received = Vec::new();
        let began = Instant::now();
        let mut clock = Duration::ZERO;
        while received.len() < count {
            if clock <= began.elapsed() {
                clock += TICK;
                tick(view, cx);
            } else {
                poll(view, cx);
            }
            received.extend(self.drain());
            assert!(
                Instant::now() < deadline,
                "received {received:?}, {:?}",
                view.read_with(cx, |this, _| (
                    this.terminal.live.status.clone(),
                    failure(this),
                    this.shell.compose.desk.sending().map(|(.., phase)| phase),
                ))
            );
        }
        received.extend(self.received(view, cx));
        received
    }

    fn drain(&self) -> Vec<String> {
        match &self.wire {
            Wire::Legacy(messages) => messages
                .try_iter()
                .filter_map(|message| match message {
                    ClientMessage::ClientShellPaneInput { events, .. } => Some(events),
                    _ => None,
                })
                .flatten()
                .map(|event| match event {
                    ClientPaneInputEvent::Paste(text) => format!("paste:{text}"),
                    ClientPaneInputEvent::TextCommit(text) => format!("text:{text}"),
                    ClientPaneInputEvent::Key { code, .. } => {
                        format!("key:{code:?}").to_lowercase()
                    }
                    other => format!("{other:?}"),
                })
                .collect(),
            Wire::Core(probe) => {
                let state = probe.lock();
                let new = &state.inputs[self.seen.get()..];
                self.seen.set(state.inputs.len());
                new.iter().map(|(_, bytes)| core_input(bytes)).collect()
            }
        }
    }
}

/// Why the draft of the terminal in front was not sent.
pub(super) fn failure(this: &Smoke) -> Option<yebisu_parity::compose::SendFailure> {
    let mut drafts = this.shell.compose.desk.drafts().iter();
    drafts.next().and_then(|(_, draft)| draft.failure)
}

/// Names the bytes that Herdr 2 wrote to a program with bracketed paste on.
fn core_input(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    if let Some(paste) = text
        .strip_prefix("\u{1b}[200~")
        .and_then(|rest| rest.strip_suffix("\u{1b}[201~"))
    {
        return format!("paste:{}", paste.replace('\r', "\n"));
    }
    match text.as_ref() {
        "\r" => "key:enter".into(),
        "\u{1b}[C" => "key:right".into(),
        text => format!("text:{text}"),
    }
}

/// One turn of the app's timer, with time for the peer's threads.
const TICK: Duration = Duration::from_millis(33);

pub(super) fn tick(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(TICK);
    poll(view, cx);
}

/// A `tick` in which no time passes for the app.
fn poll(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| this.poll_terminal(cx));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(3));
}

#[track_caller]
pub(super) fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !view.update(cx, |this, _| ready(this)) {
        assert!(
            Instant::now() < deadline,
            "status {:?}",
            view.read_with(cx, |this, _| this.terminal.live.status.clone())
        );
        tick(view, cx);
    }
}

/// Waits until no message is on its way.
#[track_caller]
pub(super) fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    until(view, cx, |this| {
        this.shell.compose.desk.sending().is_none() && this.handoff.workers == 0
    });
}

pub(super) fn connected(
    cx: &mut TestAppContext,
    core: bool,
) -> (Entity<Smoke>, &mut VisualTestContext, Peer) {
    let probe = core_mock::paste::Probe {
        bracketed: true,
        ..Default::default()
    };
    connected_to(cx, core, probe)
}

pub(super) fn connected_to(
    cx: &mut TestAppContext,
    core: bool,
    probe: core_mock::paste::Probe,
) -> (Entity<Smoke>, &mut VisualTestContext, Peer) {
    if !core {
        let (client, messages) =
            mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("peer: {error}"));
        return connected_by(cx, client, messages);
    }
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (backend, _) = core_mock::Host::default()
        .with_paste(false, probe.clone())
        .unwrap_or_else(|error| panic!("core peer: {error}"));
    view.update(cx, |this, cx| {
        this.select_host("compose-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    ready(view, cx, Wire::Core(probe))
}

/// The app with this connection to a Herdr 1 host.
pub(super) fn connected_by(
    cx: &mut TestAppContext,
    client: sheprd_client::Client,
    messages: mpsc::Receiver<ClientMessage>,
) -> (Entity<Smoke>, &mut VisualTestContext, Peer) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, _| {
        this.select_host("compose");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    ready(view, cx, Wire::Legacy(messages))
}

fn ready(
    view: Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: Wire,
) -> (Entity<Smoke>, &mut VisualTestContext, Peer) {
    cx.update(|window, _| window.activate_window());
    until(&view, cx, |this| {
        this.refresh_terminal_input();
        this.terminal.live.connected && this.terminal.input.ready
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.terminal.input.fresh_gesture();
        })
    });
    let peer = Peer::new(wire);
    peer.received(&view, cx);
    (view, cx, peer)
}

/// Taps a control, no faster after the last tap than a person does.
pub(super) fn tap(cx: &mut VisualTestContext, name: &'static str) {
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .center();
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

/// Opens the sheet; a pane that still changes size opens it a moment later.
#[track_caller]
pub(super) fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Entity<ComposeField> {
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_compose(window, cx)));
    cx.run_until_parked();
    until(view, cx, |this| this.compose_open());
    view.read_with(cx, |this, _| this.compose_field())
        .unwrap_or_else(|| panic!("the sheet did not open"))
}

/// Text as the software keyboard and an IME commit it.
pub(super) fn type_text(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    let field = view
        .read_with(cx, |this, _| this.compose_field())
        .unwrap_or_else(|| panic!("the sheet is closed"));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, text, window, cx)
        })
    });
    cx.run_until_parked();
}

pub(super) fn mark(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    let field = view
        .read_with(cx, |this, _| this.compose_field())
        .unwrap_or_else(|| panic!("the sheet is closed"));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, text, None, window, cx)
        })
    });
    cx.run_until_parked();
}

pub(super) fn text(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, cx| {
        this.compose_field()
            .map(|field| field.read(cx).composer().editor().text().to_owned())
            .unwrap_or_else(|| panic!("the sheet is closed"))
    })
}

/// Sets the Return switch through its button.
pub(super) fn press_return(view: &Entity<Smoke>, cx: &mut VisualTestContext, on: bool) {
    let now = view.read_with(cx, |this, cx| {
        this.compose_field()
            .is_some_and(|field| field.read(cx).composer().view().press_return)
    });
    if now != on {
        tap(cx, "compose-return");
    }
}

/// Sends the message as Command-Return does.
pub(super) fn send(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let field = this.compose_field().unwrap_or_else(|| panic!("closed"));
            field.update(cx, |field, cx| field.send(window, cx));
        })
    });
}
