//! The recorder over the real view and the mock Herdr 1 peer. The input
//! callbacks are the ones GPUI calls for UIKit; no test here shows how UIKit
//! itself behaves.
use super::{keys::Press, *};
use crate::{
    app::Smoke,
    device_check::{practice, tap::Tape},
    mock_peer,
};
use gpui::{
    Bounds, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, PlatformInput,
    TestAppContext, VisualTestContext, px, size,
};
use sheprd_client::protocol::ClientMessage;
use std::{
    cell::Cell,
    ops::Range,
    sync::{MutexGuard, mpsc::Receiver},
    time::{Duration, Instant},
};
use yebisu_check::{
    checks::{Check, Pattern, Seen, Verdict},
    event::{KeyPhase, LinkState, Origin, Outcome, Stamped},
};

thread_local! {
    static PASTEBOARD: Cell<i64> = const { Cell::new(0) };
}

/// The recorder's stand-in for `UIPasteboard.changeCount`.
pub(super) fn pasteboard_count() -> Option<i64> {
    Some(PASTEBOARD.get())
}

/// A connected terminal with a running tape.
pub(super) struct Rig<'a> {
    pub(super) view: Entity<Smoke>,
    pub(super) cx: &'a mut VisualTestContext,
    pub(super) wire: Receiver<ClientMessage>,
    pub(super) tape: Tape,
    _turn: Option<MutexGuard<'static, ()>>,
}

pub(super) const FIELD: Field = Field::Terminal;

pub(super) fn h1() -> String {
    practice::address("h1")
}

impl<'a> Rig<'a> {
    pub(super) fn new(cx: &'a mut TestAppContext, address: &str) -> Self {
        let turn = tap::tests::turn();
        Self {
            _turn: Some(turn),
            ..Self::in_turn(cx, address)
        }
    }

    /// As [`Self::new`] for a caller that holds the turn.
    pub(super) fn in_turn(cx: &'a mut TestAppContext, address: &str) -> Self {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.), px(1000.)));
        let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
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
        rig.cx.update(|window, _| window.refresh());
        rig.cx.run_until_parked();
        rig
    }

    #[track_caller]
    pub(super) fn until(&mut self, what: &str, mut ready: impl FnMut(&mut Smoke) -> bool) {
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
    pub(super) fn ui<R>(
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

    pub(super) fn frame(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    pub(super) fn mark(&mut self, text: &str, clause: Range<usize>) {
        self.ui(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, text, Some(clause), window, cx);
        });
    }

    pub(super) fn commit(&mut self, text: &str) {
        self.ui(|this, window, cx| this.replace_text_in_range(None, text, window, cx));
    }

    /// `firstRectForRange:` of UIKit.
    pub(super) fn ask(&mut self, range: Range<usize>) -> Option<Bounds<gpui::Pixels>> {
        self.ui(|this, window, cx| this.bounds_for_range(range, Bounds::default(), window, cx))
    }

    pub(super) fn down(&mut self, key: &'static str, held: bool) {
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

    pub(super) fn up(&mut self, key: &'static str) {
        let keystroke = Keystroke::parse(key).unwrap_or_else(|e| panic!("key: {e}"));
        self.cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        });
        self.cx.run_until_parked();
    }

    /// What was recorded since the last call, without what the test machine's
    /// speed decides.
    pub(super) fn events(&mut self) -> Vec<Event> {
        self.tape
            .take()
            .into_iter()
            .map(|(_, event)| event)
            .filter(|event| !matches!(event, Event::Stall { .. }))
            .collect()
    }

    /// The same without facts that last.
    pub(super) fn acts(&mut self) -> Vec<Event> {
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
                )
            })
            .collect()
    }

    /// Another controller moves the host's focus.
    pub(super) fn switch_pane(&mut self, pane: &str) {
        let pane = pane.to_owned();
        self.view.update(self.cx, |this, _| {
            let mut live = this.terminal.link.inbox.lock().unwrap_or_else(|e| e.into_inner());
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

    pub(super) fn disconnect(&mut self) {
        self.view.update(self.cx, |this, _| {
            let mut live = this.terminal.link.inbox.lock().unwrap_or_else(|e| e.into_inner());
            live.apply(sheprd_client::ClientEvent::Disconnected {
                reason: "test".into(),
                ssh: None,
            });
        });
        self.until("disconnected", |this| !this.terminal.live.connected);
        self.frame();
    }
}

/// `events` as a gesture's record.
pub(super) fn judge(check: &Check, events: &[Event]) -> Verdict {
    let record: Vec<Stamped> = events
        .iter()
        .zip(1..)
        .map(|(event, seq)| Stamped {
            ms: seq,
            seq,
            event: event.clone(),
        })
        .collect();
    check.judge(&Seen::new(&record, 0))
}

fn key(phase: KeyPhase, chord: &str, outcome: Outcome) -> Event {
    Event::Key {
        phase,
        chord: chord.into(),
        origin: Origin::Synthetic,
        outcome,
    }
}

fn mark(text: &str, clause: (usize, usize), accepted: bool) -> Event {
    Event::Mark {
        field: FIELD,
        text: text.into(),
        selected: Some(clause),
        accepted,
    }
}

fn commit(text: &str, composing: bool, accepted: bool) -> Event {
    Event::Commit {
        field: FIELD,
        text: text.into(),
        composing,
        accepted,
    }
}

fn dropped_key(why: &str) -> Outcome {
    Outcome::Dropped(why.into())
}

#[gpui::test]
fn a_sentence_with_a_moved_clause_is_recorded_from_kana_to_commit(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark("きょうはにほんごを", 9..9);
    rig.mark("今日は日本語を", 0..3);
    rig.mark("今日は日本語を", 3..7);
    rig.commit("今日は日本語を");
    assert_eq!(
        rig.acts(),
        [
            mark("きょうはにほんごを", (9, 9), true),
            mark("今日は日本語を", (0, 3), true),
            mark("今日は日本語を", (3, 7), true),
            commit("今日は日本語を", true, true),
        ]
    );
}
