//! The real view on a mock Herdr 1 peer with a running tape, for the tests of
//! the recorder. The input callbacks are the ones GPUI calls for UIKit; none of
//! these tests shows how UIKit itself behaves.
use super::*;
use crate::{
    app::Smoke,
    device_check::{practice, tap::Tape},
    mock_peer,
};
use gpui::{
    Bounds, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput,
    TestAppContext, VisualTestContext, px, size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    cell::Cell,
    ops::Range,
    sync::{MutexGuard, mpsc::Receiver},
    time::{Duration, Instant},
};
use yebisu_check::{
    checks::{Check, Seen, Verdict},
    event::{KeyPhase, Origin, Outcome, Stamped},
};

thread_local! {
    static PASTEBOARD: Cell<i64> = const { Cell::new(0) };
    static TYPES: RefCell<Vec<&'static str>> =
        RefCell::new(vec!["com.example.notes", "public.utf8-plain-text"]);
}

/// The test platform does not count what is put on its pasteboard.
pub(crate) fn wrote_pasteboard() {
    PASTEBOARD.set(PASTEBOARD.get() + 1);
}

/// The recorder's stand-in for `UIPasteboard.changeCount`.
#[cfg(not(target_os = "ios"))]
pub(crate) fn pasteboard_count() -> Option<i64> {
    Some(PASTEBOARD.get())
}

/// What UIKit would name for a text another app copied, or for what [`copied`] says.
#[cfg(not(target_os = "ios"))]
pub(crate) fn pasteboard_types() -> Vec<String> {
    TYPES.with_borrow(|types| types.iter().map(|name| (*name).to_owned()).collect())
}

/// Another app, or iPadOS itself, put something of these types there.
#[cfg(not(target_os = "ios"))]
pub(crate) fn copied(types: &[&'static str]) {
    TYPES.replace(types.to_vec());
    wrote_pasteboard();
}

/// A connected terminal with a running tape.
pub(crate) struct Rig<'a> {
    pub(crate) view: Entity<Smoke>,
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) wire: Receiver<ClientMessage>,
    pub(crate) tape: Tape,
    _turn: Option<MutexGuard<'static, ()>>,
}

pub(crate) const FIELD: Field = Field::Terminal;

pub(crate) fn h1() -> String {
    practice::address("h1")
}

impl<'a> Rig<'a> {
    pub(crate) fn new(cx: &'a mut TestAppContext, address: &str) -> Self {
        let turn = tap::tests::turn();
        Self {
            _turn: Some(turn),
            ..Self::in_turn(cx, address)
        }
    }

    /// As [`Self::new`] for a caller that holds the turn.
    pub(crate) fn in_turn(cx: &'a mut TestAppContext, address: &str) -> Self {
        let peer = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
        Self::with(cx, address, peer)
    }

    pub(crate) fn with(
        cx: &'a mut TestAppContext,
        address: &str,
        (client, wire): (sheprd_client::Client, Receiver<ClientMessage>),
    ) -> Self {
        PASTEBOARD.set(0);
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.), px(1000.)));
        view.update(cx, |this, _| {
            this.select_host(address);
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
            this.terminal.needs_focus = true;
        });
        cx.update(|window, _| window.activate_window());
        let mut rig = Self {
            view,
            cx,
            wire,
            tape: Tape::start(),
            _turn: None,
        };
        rig.until("ready", |this| {
            this.terminal.input.ready && this.handoff.stamp.is_some()
        });
        rig.frame();
        rig.settle();
        rig
    }

    /// Waits for the peer's frame of the size the last paint asked for.
    pub(crate) fn settle(&mut self) {
        self.until("the resized frame", |this| {
            this.refresh_terminal_input();
            this.terminal.input.ready
        });
        self.frame();
    }

    /// Waits for everything the host sends for a command, without showing any
    /// of it, and then shows it at once: how much a poll takes depends on the
    /// machine, and with it the order of the facts in the record.
    #[track_caller]
    pub(crate) fn answered(&mut self) {
        let shown = |live: &crate::live::Live| live.snapshot.as_ref().map(|s| s.revision);
        let (inbox, before) = self.view.update(self.cx, |this, _| {
            (this.terminal.link.inbox.clone(), shown(&this.terminal.live))
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            if live.pending_request.is_none()
                && live.pending_snapshot.is_none()
                && live.surface.is_some()
                && shown(&live) > before
            {
                break;
            }
            drop(live);
            assert!(Instant::now() < deadline, "timeout: the host's answer");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.settle();
    }

    #[track_caller]
    pub(crate) fn until(&mut self, what: &str, mut ready: impl FnMut(&mut Smoke) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.cx.run_until_parked();
            if self.view.update(self.cx, |this, cx| {
                this.poll_terminal(cx);
                ready(this)
            }) {
                self.cx.run_until_parked();
                return;
            }
            assert!(Instant::now() < deadline, "timeout: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Runs `f` as one callback of UIKit would run, then draws.
    pub(crate) fn ui<R>(
        &mut self,
        f: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
    ) -> R {
        let view = self.view.clone();
        let result = self
            .cx
            .update(|window, cx| view.update(cx, |this, cx| f(this, window, cx)));
        self.cx.run_until_parked();
        result
    }

    pub(crate) fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    pub(crate) fn mark(&mut self, text: &str, clause: Range<usize>) {
        self.ui(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, text, Some(clause), window, cx);
        });
    }

    pub(crate) fn commit(&mut self, text: &str) {
        self.ui(|this, window, cx| this.replace_text_in_range(None, text, window, cx));
    }

    /// `firstRectForRange:` of UIKit.
    pub(crate) fn ask(&mut self, range: Range<usize>) -> Option<Bounds<gpui::Pixels>> {
        self.ui(|this, window, cx| this.bounds_for_range(range, Bounds::default(), window, cx))
    }

    pub(crate) fn down(&mut self, key: &'static str, held: bool) {
        let keystroke = Keystroke::parse(key)
            .unwrap_or_else(|e| panic!("key: {e}"))
            .with_simulated_ime();
        self.cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke,
                    is_held: held,
                    prefer_character_input: false,
                }),
                cx,
            );
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn up(&mut self, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("key: {e}"));
        self.cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        });
        self.cx.run_until_parked();
    }

    /// What was recorded since the last call, without what the test machine's
    /// speed decides.
    pub(crate) fn events(&mut self) -> Vec<Event> {
        self.tape
            .take()
            .into_iter()
            .map(|(_, event)| event)
            .filter(|event| !matches!(event, Event::Stall { .. }))
            .collect()
    }

    /// The same without facts that last.
    pub(crate) fn acts(&mut self) -> Vec<Event> {
        self.events()
            .into_iter()
            .filter(|event| {
                !matches!(
                    event,
                    Event::Screen { .. }
                        | Event::Geometry { .. }
                        | Event::Keyboard { .. }
                        | Event::Link { .. }
                        | Event::Focus { .. }
                        | Event::Drawn { .. }
                        | Event::Frame { .. }
                        | Event::Scrolled { .. }
                )
            })
            .collect()
    }

    /// Another controller moves the host's focus.
    pub(crate) fn switch_pane(&mut self, pane: &str) {
        let pane = pane.to_owned();
        self.view.update(self.cx, |this, _| {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut snapshot = live
                .snapshot
                .as_deref()
                .cloned()
                .unwrap_or_else(|| panic!("snapshot"));
            snapshot.focused_pane_id = Some(pane);
            live.snapshot = Some(std::sync::Arc::new(snapshot));
            live.dirty = true;
        });
        self.until("the other pane", |this| this.handoff.stamp.is_some());
    }

    pub(crate) fn disconnect(&mut self) {
        self.view.update(self.cx, |this, _| {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            live.apply(sheprd_client::ClientEvent::Disconnected {
                reason: "test".into(),
                ssh: None,
            });
        });
        self.until("disconnected", |this| !this.terminal.live.connected);
        self.frame();
    }
}

impl Rig<'_> {
    /// What the terminal got since the last call, on the peer's side. A paste
    /// sent now marks the end.
    pub(crate) fn received(&mut self) -> Vec<ClientPaneInputEvent> {
        let end = ClientPaneInputEvent::Paste("end".into());
        self.until("the queue is sent", |this| this.terminal.input.flushed());
        self.view.update(self.cx, |this, _| {
            let boot = this.terminal.live.boot.clone().unwrap_or_default();
            let handle = this.terminal.link.handle.as_ref();
            handle
                .unwrap_or_else(|| panic!("handle"))
                .send_input(&boot, "w1:p1", [end.clone()])
                .unwrap_or_else(|e| panic!("end: {e}"));
        });
        let mut got = Vec::new();
        loop {
            let message = self.wire.recv_timeout(Duration::from_secs(10));
            match message.unwrap_or_else(|e| panic!("wire: {e}")) {
                ClientMessage::ClientShellPaneInput { events, .. } => got.extend(events),
                _ => continue,
            }
            if got.last() == Some(&end) {
                got.pop();
                return got;
            }
        }
    }

    /// A finished selection over the first five cells of the screen.
    pub(crate) fn select_first_word(&mut self) {
        self.ui(|this, _, cx| {
            this.sync_handoff();
            let surface = this.terminal.live.surface.as_ref();
            let frame = surface.unwrap_or_else(|| panic!("surface")).frame.clone();
            this.handoff.selection = Some(crate::handoff::Selection {
                frame: std::sync::Arc::new(frame),
                anchor: (0, 0),
                end: (4, 0),
                dragging: false,
            });
            cx.notify();
        });
        self.frame();
    }
}

/// `events` as a gesture's record.
pub(crate) fn judge(check: &Check, events: &[Event]) -> Verdict {
    let record: Vec<Stamped> = events
        .iter()
        .zip(1..)
        .map(|(event, seq)| Stamped {
            ms: seq,
            seq,
            event: event.clone(),
        })
        .collect();
    // Long after the last event: nothing is given more time to come right.
    check.judge(&Seen::new(&record, 0).at(60_000))
}

pub(crate) fn key(phase: KeyPhase, chord: &str, outcome: Outcome) -> Event {
    Event::Key {
        phase,
        chord: chord.into(),
        origin: Origin::Synthetic,
        outcome,
        characters: None,
        usage: None,
    }
}

pub(crate) fn mark(text: &str, clause: (usize, usize), accepted: bool) -> Event {
    Event::Mark {
        field: FIELD,
        text: text.into(),
        selected: Some(clause),
        accepted,
        // The terminal keeps nothing but the composition; a text that was
        // refused stands nowhere.
        at: accepted.then_some(0),
        client: None,
        retired: false,
    }
}

pub(crate) fn commit(text: &str, composing: bool, accepted: bool) -> Event {
    Event::Commit {
        field: FIELD,
        text: text.into(),
        composing,
        accepted,
        client: None,
        retired: false,
        via: None,
    }
}

pub(crate) fn dropped_key(why: &str) -> Outcome {
    Outcome::Dropped(why.into())
}
