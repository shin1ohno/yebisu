//! SH1-156 real event adapters; receipts end at a FIFO sentinel, not a sleep.
//! These fixtures prove app routing, not physical UIKit callback delivery.
use crate::{
    app::Smoke,
    find::closing_press::TEST_OLDEST_HOLD,
    live::Live,
    mock_peer,
    navigation_order_tests::peer::{self, Bench, P1, P2, Say, bench},
};
use gpui::{
    Context, Entity, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext, VisualTestContext, Window,
};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientMessage, ClientPaneInputEvent};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// The first frame has arrived: snapshot and surface give an input
/// destination. `live.connected` alone can precede them, and a test that then
/// asserts input readiness raced the frame (check job 134168722774).
pub(crate) fn has_destination(this: &Smoke) -> bool {
    crate::terminal_input::destination(&this.terminal.live, this.terminal.link.generation).is_some()
}
pub(crate) fn wait_frame(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    ready: impl Fn(&Smoke) -> bool,
) {
    wait_update(view, cx, "SH1-156 frame timeout", |this| ready(this));
}

pub(crate) fn wait_update(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    timeout_message: &str,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            ready(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "{timeout_message}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn key(
    this: &mut Smoke,
    name: &'static str,
    held: bool,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) {
    this.terminal_key_down(
        &KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap_or_else(|e| panic!("key: {e}")),
            is_held: held,
            prefer_character_input: false,
        },
        window,
        cx,
    );
}
pub(crate) fn release(
    this: &mut Smoke,
    name: &'static str,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) {
    this.terminal_key_up(
        &KeyUpEvent {
            keystroke: Keystroke::parse(name).unwrap_or_else(|e| panic!("key: {e}")),
        },
        window,
        cx,
    );
}
pub(crate) fn install(this: &mut Smoke, client: sheprd_client::Client) {
    this.select_host("sandbox");
    let generation = this.terminal.link.reset();
    this.terminal.link.install(generation, Ok(client));
    this.terminal.open = true;
}
pub(crate) fn prepare(this: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>) {
    this.terminal_focus.focus(window, cx);
    this.terminal.size = None;
    this.refresh_terminal_input();
    this.sync_handoff();
}
pub(crate) fn select(this: &mut Smoke, range: bool, window: &mut Window, cx: &mut Context<Smoke>) {
    this.toggle_selection();
    if range {
        this.terminal.geometry = crate::input_geometry::InputGeometry {
            grid: gpui::Bounds::new(
                gpui::point(gpui::px(0.), gpui::px(0.)),
                gpui::size(gpui::px(640.), gpui::px(480.)),
            ),
            cell_width: 8.,
            cell_height: 20.,
            slide: None,
        };
        this.selection_down(
            &gpui::MouseDownEvent {
                position: gpui::point(gpui::px(12.), gpui::px(30.)),
                button: gpui::MouseButton::Left,
                click_count: 1,
                modifiers: Default::default(),
                first_mouse: false,
            },
            window,
            cx,
        );
        assert!(
            this.handoff.selection.is_some(),
            "real selection adapter must select a cell"
        );
    }
}
/// A reader holding the inbox may leave readiness unchanged. In that case
/// the caller must wait for another update before sending a wire fence.
pub(crate) fn try_sentinel(this: &mut Smoke, pane: &str) -> bool {
    this.terminal.size = None;
    this.refresh_terminal_input();
    this.flush_terminal();
    if !this.terminal.input.flushed() {
        return false;
    }
    this.terminal
        .link
        .handle
        .as_ref()
        .unwrap_or_else(|| panic!("handle"))
        .send_input(
            "boot-v1",
            pane,
            [ClientPaneInputEvent::Paste("SH1-156-end".into())],
        )
        .unwrap_or_else(|e| panic!("sentinel: {e}"));
    true
}

pub(crate) fn sentinel(this: &mut Smoke, pane: &str) {
    assert!(
        try_sentinel(this, pane),
        "drain size-held inputs before sentinel"
    );
}
pub(crate) fn receive(
    wire: &mpsc::Receiver<ClientMessage>,
    pane: &str,
) -> Vec<ClientPaneInputEvent> {
    let mut result = Vec::new();
    loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"));
        match message {
            ClientMessage::ClientShellPaneInput { pane_id, events } => {
                assert_eq!(pane_id, pane, "no input to a stale target");
                for event in events {
                    if event == ClientPaneInputEvent::Paste("SH1-156-end".into()) {
                        return result;
                    }
                    result.push(event);
                }
            }
            ClientMessage::ClientShellPopupInput { .. } => panic!("input escaped to popup"),
            _ => {}
        }
    }
}
pub(crate) fn expected_key(
    code: ClientKeyCode,
    modifiers: u8,
    kind: ClientKeyKind,
    report: bool,
) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code,
        modifiers,
        kind,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: report,
        physical_key_id: None,
        windows_record: None,
    }
}

/// How a selection starts: Select alone, Select with a range, or a plain drag
/// with Start: Drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Start {
    Select,
    Range,
    Drag,
}
impl Start {
    pub(crate) fn begin(self, view: &Entity<Smoke>, cx: &mut VisualTestContext) {
        view.update(cx, |this, _| {
            this.handoff.drag_select = self == Self::Drag;
            if self != Self::Drag {
                this.toggle_selection();
            }
        });
        if self != Self::Select {
            peer::drag(cx);
        }
        view.update(cx, |this, _| {
            assert_eq!(this.handoff.selection.is_some(), self != Self::Select);
            assert!(this.handoff.blocks_input());
        });
    }
    /// The selection as it was begun, still in the way of typing.
    fn assert_kept(self, bench: &mut Bench, what: &str) {
        bench.with(|this, _, _| {
            assert_eq!(this.handoff.select_mode, self != Self::Drag, "{what}");
            assert_eq!(
                this.handoff.selection.is_some(),
                self != Self::Select,
                "{what}"
            );
            assert!(this.handoff.blocks_input(), "{what}");
        });
        assert_eq!(bench.highlights() > 0, self != Self::Select, "{what}");
    }
}

#[gpui::test]
fn sh1_156_selection_new_press_resumes_without_discarded_commit(cx: &mut TestAppContext) {
    for (items, start) in [
        ("s156/hw-7.1 hw-7.2", Start::Select),
        ("s156/hw-7.3 hw-7.4 hw-7.13", Start::Range),
        ("s156/hw-7.5 hw-7.6 hw-7.15", Start::Drag),
    ] {
        for (first, report, composed) in [
            ("ctrl-a", false, true),
            ("ctrl-a", true, true),
            ("left", false, true),
            // The step as written has no composition, so no discard fence.
            ("ctrl-a", false, false),
            ("left", false, false),
        ] {
            let what = format!(
                "{items} {start:?}, first key {first}, report={report}, composed={composed}"
            );
            let mut bench = bench(cx, &[]);
            bench.say(&[Say::ReportAll(report)]);
            bench.poll();
            if composed {
                bench.mark("discarded");
            }
            start.begin(&bench.view, bench.cx);
            bench.with(|this, _, _| {
                assert_eq!(this.terminal.input.requires_gesture(), composed, "{what}");
            });
            bench.commit("discarded");
            // A repeat from an earlier press must neither exit selection nor leak.
            bench.key_down("ctrl-a", true);
            start.assert_kept(&mut bench, &what);
            if start != Start::Select {
                bench.key_down("cmd-c", false);
                bench.key_up("cmd-c");
                start.assert_kept(&mut bench, &format!("s156/hw-7.18 {what}"));
                bench.with(|this, _, _| {
                    assert_eq!(this.handoff.clipboard_writes, 1, "s156/hw-7.18 {what}");
                });
            }
            bench.key_down(first, false);
            // Before any poll, which would draw the window again by itself.
            assert_eq!(
                bench.highlights_on_screen(),
                0,
                "{what}: the key left the highlight on the screen"
            );
            bench.with(|this, _, _| {
                assert!(!this.handoff.select_mode, "{what}: Select stayed on");
                assert!(this.handoff.selection.is_none(), "{what}: a range is left");
                assert!(!this.handoff.blocks_input(), "{what}: typing is blocked");
            });
            assert_eq!(bench.highlights(), 0, "{what}: a highlight is painted");
            if composed {
                bench.commit("discarded");
            }
            bench.key_up(first);
            bench.key_down("ctrl-e", false);
            bench.key_up("ctrl-e");
            bench.with(|this, _, _| {
                assert_eq!(
                    this.terminal.input.requires_gesture(),
                    composed,
                    "{what}: key retired no native IME session"
                );
            });
            let first = if first == "left" {
                "Left/0"
            } else {
                "Char('a')/2"
            };
            let mut expected = Vec::new();
            for key in [first, "Char('e')/2"] {
                expected.push(format!("{P1} Press {key}"));
                if report {
                    expected.push(format!("{P1} Release {key}"));
                }
            }
            assert_eq!(bench.received(), expected, "{what}: each key once");
        }
    }
}

/// s156/hw-7.17: the key is down before the selection starts, so only its
/// repeats and its release arrive after it. Nothing was composed, so no
/// discard fence takes them either.
#[gpui::test]
fn sh1_156_repeats_of_a_held_key_keep_the_selection(cx: &mut TestAppContext) {
    for start in [Start::Select, Start::Range, Start::Drag] {
        for (key, arrives) in [
            ("ctrl-a", "Press Char('a')/2"),
            ("left", "Press Left/0"),
            ("k", "k"),
        ] {
            let what = format!("s156/hw-7.17 {start:?} with {key} held");
            let mut bench = bench(cx, &[]);
            bench.type_key(key);
            start.begin(&bench.view, bench.cx);
            bench.with(|this, _, _| assert!(!this.terminal.input.requires_gesture(), "{what}"));
            for _ in 0..3 {
                assert!(bench.key_down(key, true), "{what}: left for UIKit to type");
                start.assert_kept(&mut bench, &what);
            }
            bench.key_up(key);
            start.assert_kept(&mut bench, &what);
            assert_eq!(bench.received(), [format!("{P1} {arrives}")], "{what}");
        }
    }
}

/// d01 (dc-r1r2/r2-4.2, r2-4.3): the focus moves while a key is held. Its
/// repeats and its release belong to the pane it was pressed in.
#[gpui::test]
fn a_held_key_does_not_follow_a_remote_focus_change(cx: &mut TestAppContext) {
    const PRESS: &str = "Press Char('c')/2";
    for report in [false, true] {
        for (name, change, lands) in [
            (
                "another client focuses p2",
                &[Say::Snapshot(P2, 8), Say::Surface(P2, 8)][..],
                P2,
            ),
            ("a popup opens", &[Say::Popup(P1, 7, "popup-1")], "popup-1"),
            (
                "another client shows another tab",
                &[Say::Snapshot("w1:p4", 8), Say::Surface("w1:p4", 8)],
                "w1:p4",
            ),
        ] {
            let what = format!("d01 {name}, report={report}");
            let mut bench = bench(cx, &[]);
            bench.list("w1:p4");
            bench.say(&[Say::ReportAll(report)]);
            bench.poll();
            bench.key_down("ctrl-c", false);
            bench.key_down("ctrl-c", true);
            bench.say(change);
            bench.poll();
            assert_eq!(bench.typing_goes_to().as_deref(), Some(lands), "{what}");
            for _ in 0..2 {
                bench.key_down("ctrl-c", true);
            }
            bench.key_up("ctrl-c");
            let mut expected = vec![format!("{P1} {PRESS}"), format!("{P1} Repeat Char('c')/2")];
            assert_eq!(bench.received(), expected, "{what}: the held key went on");
            // A new press is meant for the pane that is shown.
            bench.key_down("ctrl-c", false);
            bench.key_up("ctrl-c");
            expected.push(format!("{lands} {PRESS}"));
            if report {
                expected.push(format!("{lands} Release Char('c')/2"));
            }
            assert_eq!(bench.received(), expected, "{what}: a fresh Ctrl-C");
        }
    }
    // The same pane after a gap in the frames: the key goes on repeating.
    let mut same = bench(cx, &[]);
    same.key_down("ctrl-c", false);
    same.list("w1:p5");
    same.say(&[Say::Snapshot(P1, 8)]);
    same.poll();
    assert_eq!(same.typing_goes_to(), None, "fixture: a gap");
    same.say(&[Say::Surface(P1, 8)]);
    same.poll();
    same.key_down("ctrl-c", true);
    assert_eq!(
        same.received(),
        [format!("{P1} {PRESS}"), format!("{P1} Repeat Char('c')/2")],
        "a repeat in the pane of its press"
    );
}

/// A key as the iPad sends it. UIKit types a letter the app did not take, and
/// repeats it as text; the app's own timer repeats the other keys.
fn hardware_key(bench: &mut Bench, key: &'static str, is_held: bool) {
    let letter = key.len() == 1;
    TEST_OLDEST_HOLD.with(|hold| hold.set(Some(Duration::from_secs(1))));
    if (is_held && letter) || (!bench.key_down(key, is_held) && letter) {
        bench.commit(key);
    }
    TEST_OLDEST_HOLD.with(|hold| hold.set(None));
}

/// d01: UIKit types a letter that the app left to it, and repeats it as text
/// without another KeyDown. Those letters belong to the pane of the press too.
#[gpui::test]
fn a_held_letter_is_not_typed_on_in_the_next_pane(cx: &mut TestAppContext) {
    let hold = |age| TEST_OLDEST_HOLD.with(|hold| hold.set(age));
    let gap = [Say::Snapshot(P2, 8)];
    let moved = [Say::Snapshot(P2, 8), Say::Surface(P2, 8)];
    for (key, letter) in [("j", "j"), ("shift-j", "J"), ("space", " ")] {
        for (name, before, after, first) in [
            (
                "pressed in p1",
                &[][..],
                &moved[..],
                vec![format!("{P1} {letter}")],
            ),
            ("pressed in a gap", &gap, &[Say::Surface(P2, 8)], vec![]),
        ] {
            let what = format!("d01 {key} {name}");
            let mut bench = bench(cx, &[]);
            bench.say(before);
            bench.poll();
            hold(Some(Duration::ZERO));
            assert!(!bench.key_down(key, false), "{what}: UIKit types it");
            bench.commit(letter);
            bench.say(after);
            bench.poll();
            assert_eq!(bench.typing_goes_to().as_deref(), Some(P2), "{what}");
            hold(Some(Duration::from_secs(1)));
            bench.commit(letter);
            bench.commit(letter);
            assert_eq!(bench.received(), first, "{what}: the held letter went on");
            // Another letter that is pressed meanwhile is meant for p2.
            bench.key_down("k", false);
            bench.commit("k");
            bench.key_up("k");
            bench.key_up(key);
            bench.key_down(key, false);
            bench.commit(letter);
            bench.key_up(key);
            hold(None);
            let fresh = ["k", letter].map(|letter| format!("{P2} {letter}"));
            let expected = [&first[..], &fresh].concat();
            assert_eq!(bench.received(), expected, "{what}: fresh presses");
        }
    }
    // A release can be lost. With no key down the same letter is typed anew,
    // for example on the software keyboard, which sends no KeyDown.
    let mut bench = bench(cx, &[]);
    bench.key_down("j", false);
    bench.say(&moved);
    bench.poll();
    bench.commit("j");
    assert_eq!(bench.received(), [format!("{P2} j")], "d01 a lost release");
}

/// d01: a key that goes down while nothing takes input belongs to no pane, so
/// it does not go on repeating in the one that takes input next.
#[gpui::test]
fn a_key_pressed_while_nothing_takes_input_reaches_no_pane(cx: &mut TestAppContext) {
    const TAB: &str = "w1:p4";
    let tap = |bench: &mut Bench| {
        bench.click("sidebar-space-sandbox-w2");
        bench.requested(1);
    };
    let command = |bench: &mut Bench| {
        bench.with(|this, _, _| {
            this.run_action(sheprd_commands::Command::Tab)
                .unwrap_or_else(|e| panic!("New tab: {e}"));
        });
        bench.requested(1);
    };
    let gap = |bench: &mut Bench| {
        bench.say(&[Say::Snapshot(P2, 8)]);
        bench.poll();
    };
    type Row<'a> = (&'a str, &'a dyn Fn(&mut Bench), &'a [Say], &'static str);
    let rows: [Row; 4] = [
        (
            "a move waits",
            &tap,
            &[Say::Snapshot(P2, 8), Say::Surface(P2, 8), Say::Answer],
            P2,
        ),
        ("a move is refused", &tap, &[Say::Error], P1),
        (
            "a command waits",
            &command,
            &[Say::Answer, Say::Snapshot(TAB, 8), Say::Surface(TAB, 8)],
            TAB,
        ),
        ("a frame is pending", &gap, &[Say::Surface(P2, 8)], P2),
    ];
    for (name, pause, resume, lands) in rows {
        for (key, fresh) in [("ctrl-c", "Press Char('c')/2"), ("j", "j")] {
            let what = format!("d01 {name}, {key}");
            let mut bench = bench(cx, &[]);
            pause(&mut bench);
            assert_eq!(bench.typing_goes_to(), None, "{what}: fixture");
            hardware_key(&mut bench, key, false);
            bench.say(resume);
            bench.poll();
            assert_eq!(bench.typing_goes_to().as_deref(), Some(lands), "{what}");
            for _ in 0..2 {
                hardware_key(&mut bench, key, true);
            }
            bench.key_up(key);
            assert_eq!(bench.received(), [""; 0], "{what}: the held key went on");
            hardware_key(&mut bench, key, false);
            bench.key_up(key);
            assert_eq!(
                bench.received(),
                [format!("{lands} {fresh}")],
                "{what}: a new press"
            );
        }
    }
}

/// d01: the same when the owner shows another host under a held key.
#[gpui::test]
fn a_held_key_does_not_follow_a_host_switch(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, first) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, client));
    wait_frame(&view, cx, has_destination);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            key(this, "ctrl-c", false, window, cx);
            sentinel(this, "w1:p1");
        })
    });
    let press = |name| expected_key(ClientKeyCode::Char(name), 2, ClientKeyKind::Press, false);
    assert_eq!(receive(&first, "w1:p1"), [press('c')], "positive control");
    let (client, second) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("other");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    wait_frame(&view, cx, has_destination);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            key(this, "ctrl-c", true, window, cx);
            release(this, "ctrl-c", window, cx);
            key(this, "ctrl-a", false, window, cx);
            sentinel(this, "w1:p1");
        })
    });
    assert_eq!(
        receive(&second, "w1:p1"),
        [press('a')],
        "d01: a repeat reached the other host"
    );
}

#[gpui::test]
fn sh1_156_generation_change_closes_select_mode_before_new_input(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (old, old_wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, old));
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    let old_destination = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            let destination = this
                .terminal
                .input
                .destination
                .clone()
                .unwrap_or_else(|| panic!("destination"));
            select(this, true, window, cx);
            this.terminal.link.reset();
            this.terminal.live = Live::default();
            this.refresh_terminal_input();
            this.sync_handoff();
            assert!(
                !this.handoff.select_mode,
                "reconnect carried selection mode"
            );
            key(this, "ctrl-b", false, window, cx);
            destination
        })
    });
    let (new, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.terminal
            .link
            .install(this.terminal.link.generation, Ok(new));
    });
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            assert_ne!(
                this.terminal.input.destination.as_ref(),
                Some(&old_destination)
            );
            this.send_terminal(crate::terminal_input::GeneratedInput {
                destination: old_destination,
                event: ClientPaneInputEvent::TextCommit("stale-generation".into()),
            });
            key(this, "ctrl-a", false, window, cx);
            sentinel(this, "w1:p1");
        })
    });
    assert_eq!(
        receive(&wire, "w1:p1"),
        vec![expected_key(
            ClientKeyCode::Char('a'),
            2,
            ClientKeyKind::Press,
            false
        )]
    );
    assert!(!old_wire.try_iter().any(|m| matches!(
        m,
        ClientMessage::ClientShellPaneInput { .. } | ClientMessage::ClientShellPopupInput { .. }
    )));
    view.update(cx, |this, _| this.terminal.link.pause());
}

#[gpui::test]
fn sh1_156_response_before_projection_keeps_real_key_adapter_fenced(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire, release_projection) =
        mock_peer::connect_response_first().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| install(this, client));
    wait_frame(&view, cx, |this| this.terminal.live.surface.is_some());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            prepare(this, window, cx);
            this.navigate_board(
                "sandbox",
                crate::board::Target::Agent("w2:p2".into()),
                "boot-v1",
                this.terminal.link.generation,
            )
            .unwrap_or_else(|e| panic!("navigate: {e}"));
            key(this, "ctrl-b", false, window, cx);
        })
    });
    wait_frame(&view, cx, |this| {
        this.terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .completed_request
            .is_some()
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.terminal.navigating.is_some());
            key(this, "ctrl-c", false, window, cx);
        })
    });
    release_projection
        .send(())
        .unwrap_or_else(|e| panic!("release: {e}"));
    wait_frame(&view, cx, |this| {
        this.terminal.navigating.is_none()
            && this
                .terminal
                .live
                .snapshot
                .as_ref()
                .is_some_and(|s| s.focused_pane_id.as_deref() == Some("w2:p2"))
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            key(this, "ctrl-a", false, window, cx);
            key(this, "left", false, window, cx);
            sentinel(this, "w2:p2");
        })
    });
    assert_eq!(
        receive(&wire, "w2:p2"),
        vec![
            expected_key(ClientKeyCode::Char('a'), 2, ClientKeyKind::Press, false),
            expected_key(ClientKeyCode::Left, 0, ClientKeyKind::Press, false),
        ]
    );
    view.update(cx, |this, _| this.terminal.link.pause());
}
