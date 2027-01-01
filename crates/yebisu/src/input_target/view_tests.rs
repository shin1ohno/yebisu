//! The place the input core is told, through the real app, links and
//! workers; and input sent by name while the place moves.
use super::super::tests::pane;
use super::*;
use crate::{board::Target as Board, core::Command, mock_peer, shell::HerdrKind};
use gpui::{AppContext, Entity, TestAppContext};
use sheprd_client::protocol::ClientMessage;
use std::{sync::mpsc::Receiver, time::Duration};
use yebisu_input::Dest;

const BOUND: Duration = Duration::from_secs(30);

fn until(view: &Entity<Smoke>, cx: &mut TestAppContext, what: &str, done: impl Fn(&Smoke) -> bool) {
    let deadline = Instant::now() + BOUND;
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        done(this)
    }) {
        assert!(
            Instant::now() < deadline,
            "{what}: {:?}",
            view.read_with(cx, |this, _| this.shown_terminal())
        );
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn live(this: &Smoke) -> Option<Target> {
    match this.shown_terminal().dest {
        Dest::Live(target) => Some(target),
        _ => None,
    }
}
fn text(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::TextCommit(text.into())
}
fn herdr1(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    host: &str,
    client: sheprd_client::Client,
) -> u64 {
    let generation = view.update(cx, |this, _| {
        this.select_host_kind(host, HerdrKind::Herdr1);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        generation
    });
    until(view, cx, "a frame", |this| live(this).is_some());
    generation
}
/// The next input the peer gets: its pane and its text.
fn next(wire: &Receiver<ClientMessage>) -> (String, String) {
    loop {
        match wire.recv_timeout(BOUND) {
            Ok(ClientMessage::ClientShellPaneInput { pane_id, events }) => {
                let [ClientPaneInputEvent::TextCommit(text)] = events.as_slice() else {
                    panic!("{events:?}");
                };
                return (pane_id, text.clone());
            }
            Ok(_) => {}
            Err(error) => panic!("no input: {error}"),
        }
    }
}

/// O9: the reply to a command comes before the projection that shows its
/// result. Until that is drawn the place is the answer still to come.
#[gpui::test]
fn a_herdr_1_command_is_answered_by_its_projection(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let (client, wire, release) =
        mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer: {e}"));
    let generation = herdr1(&view, cx, "sandbox", client);
    let old = pane(generation, "w1:p1");
    let asked = view.update(cx, |this, _| {
        assert_eq!(this.shown_terminal().dest, Dest::Live(old.clone()));
        this.run_action(sheprd_commands::Command::SplitRight)
            .unwrap_or_else(|e| panic!("split: {e}"));
        let Dest::Expected(asked) = this.shown_terminal().dest else {
            panic!("the command moves the place: {:?}", this.shown_terminal());
        };
        // The reply alone, with the old projection still drawn.
        let request = this
            .terminal
            .navigating
            .as_ref()
            .map(|navigation| navigation.request.clone());
        this.terminal.live.completed_request = request;
        crate::board::finish_navigation(&mut this.terminal);
        assert_eq!(this.shown_terminal().dest, Dest::Expected(asked));
        // The old terminal is in reach for what was typed before.
        assert!(this.shown_terminal().reach.contains(&old));
        this.send_input(&old, text("typed before"))
            .unwrap_or_else(|why| panic!("{why:?}"));
        asked
    });
    release.send(()).unwrap_or_else(|e| panic!("release: {e}"));
    until(&view, cx, "the split", |this| {
        !matches!(this.shown_terminal().dest, Dest::Expected(_))
    });
    until(&view, cx, "the split's frame", |this| live(this).is_some());
    let new = view.update(cx, |this, _| {
        let new = live(this).unwrap_or_else(|| panic!("live"));
        assert_eq!(this.terminal.switch.led_to(asked), Some(&new));
        assert_ne!(new, old, "answered by the old pane");
        this.send_input(&new, text("typed after"))
            .unwrap_or_else(|why| panic!("{why:?}"));
        new
    });
    let crate::terminal::InputTarget::Pane(new) = new.target else {
        panic!("a pane");
    };
    assert_eq!(next(&wire), ("w1:p1".into(), "typed before".into()));
    assert_eq!(next(&wire), (new, "typed after".into()));
}

/// A zoom keeps the terminal: a composition in it must not be ended.
#[gpui::test]
fn a_zoom_does_not_move_the_place(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let (client, _wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let generation = herdr1(&view, cx, "sandbox", client);
    let same = pane(generation, "w1:p1");
    view.update(cx, |this, _| {
        this.run_action(sheprd_commands::Command::Zoom)
            .unwrap_or_else(|e| panic!("zoom: {e}"));
        assert!(this.terminal.navigating.is_some());
    });
    until(&view, cx, "the zoom", |this| {
        let dest = this.shown_terminal().dest;
        assert!(
            matches!(&dest, Dest::Live(target) | Dest::Pending(target) if *target == same),
            "{dest:?}"
        );
        this.terminal.navigating.is_none()
    });
}

/// A host that never answers: what waits for it is not kept for ever.
#[gpui::test]
fn an_unanswered_command_ends(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let (client, _wire) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    let generation = herdr1(&view, cx, "sandbox", client);
    view.update(cx, |this, cx| {
        this.navigate_board(
            "sandbox",
            Board::Agent("w2:p2".into()),
            "boot-v1",
            generation,
        )
        .unwrap_or_else(|e| panic!("navigate: {e}"));
        let before = this.shown_terminal();
        let Dest::Expected(asked) = before.dest else {
            panic!("{before:?}");
        };
        this.poll_input_transport(Instant::now() + Duration::from_secs(4), cx);
        assert_eq!(this.shown_terminal().dest, before.dest);
        this.poll_input_transport(Instant::now() + Duration::from_secs(6), cx);
        let after = this.shown_terminal();
        assert_eq!(after.dest, Dest::Live(pane(generation, "w1:p1")));
        assert_eq!(this.terminal.switch.led_to(asked), None);
        assert!(this.terminal.navigating.is_none());
    });
}

/// A command that was acknowledged and whose result is not shown: what is
/// drawn may still be the old pane, so it is no answer. A host that cannot
/// name the projection is taken at its word.
#[gpui::test]
fn an_acknowledged_command_without_a_projection_is_no_answer(cx: &mut TestAppContext) {
    for named in [true, false] {
        let view = cx.new(Smoke::new);
        let (client, _wire, _release) =
            mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer: {e}"));
        let generation = herdr1(&view, cx, "sandbox", client);
        view.update(cx, |this, cx| {
            this.run_action(sheprd_commands::Command::SplitRight)
                .unwrap_or_else(|e| panic!("split: {e}"));
            let Dest::Expected(asked) = this.shown_terminal().dest else {
                panic!("{:?}", this.shown_terminal());
            };
            let live = &mut this.terminal.live;
            live.barrier = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| panic!("lock: {e}"))
                .barrier
                .clone()
                .filter(|_| named);
            assert_eq!(live.barrier.is_some(), named);
            live.completed_request = this
                .terminal
                .navigating
                .as_ref()
                .map(|navigation| navigation.request.clone());
            this.poll_input_transport(Instant::now() + Duration::from_secs(6), cx);
            let after = this.shown_terminal();
            assert_eq!(after.dest, Dest::Live(pane(generation, "w1:p1")));
            assert_eq!(this.terminal.switch.led_to(asked).is_some(), !named);
        });
    }
}

/// The host left stays connected: what was typed for it goes there, and
/// what is typed now waits for the new one.
#[gpui::test]
fn the_host_left_still_takes_its_input(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let (first, first_wire) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let left = pane(herdr1(&view, cx, "first", first), "w1:p1");
    let (second, second_wire) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let (generation, asked) = view.update(cx, |this, _| {
        this.select_host_kind("second", HerdrKind::Herdr1);
        let Dest::Expected(asked) = this.shown_terminal().dest else {
            panic!("another host was asked for: {:?}", this.shown_terminal());
        };
        this.send_input(&left, text("for the first"))
            .unwrap_or_else(|why| panic!("{why:?}"));
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(second));
        (generation, asked)
    });
    until(&view, cx, "the second host", |this| live(this).is_some());
    view.update(cx, |this, _| {
        let shown = this.shown_terminal();
        let there = pane(generation, "w1:p1");
        assert_eq!(this.terminal.switch.led_to(asked), Some(&there));
        assert_eq!(shown.dest, Dest::Live(there));
        assert!(shown.reach.contains(&left));
        this.send_input(&pane(generation, "w1:p1"), text("for the second"))
            .unwrap_or_else(|why| panic!("{why:?}"));
        // A connection nobody has.
        assert_eq!(
            this.send_input(&pane(generation + 1000, "w1:p1"), text("leak")),
            Err(Why::TerminalGone)
        );
    });
    assert_eq!(next(&first_wire), ("w1:p1".into(), "for the first".into()));
    assert_eq!(
        next(&second_wire),
        ("w1:p1".into(), "for the second".into())
    );

    // Back to a host that shows its frame: answered at once.
    view.update(cx, |this, cx| {
        this.select_host_kind("first", HerdrKind::Herdr1);
        this.poll_terminal(cx);
        let shown = this.shown_terminal();
        assert_eq!(shown.dest, Dest::Live(left.clone()));
        let asked = this.terminal.switch.newest().unwrap_or_default();
        assert_eq!(this.terminal.switch.led_to(asked), Some(&left));
    });
}

/// Herdr 2: every command that can move the person expects its answer, and
/// what follows the switch for the tab left still arrives.
#[gpui::test]
fn a_herdr_2_switch_is_answered_with_its_terminal(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let host = crate::core_mock::Host::default();
    host.set_live(&[]);
    let probe = crate::core_mock::paste::Probe::default();
    let (backend, _receipts) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("mock: {e}"));
    view.update(cx, |this, cx| {
        this.select_host_kind("sandbox", HerdrKind::Herdr2);
        this.connect_core_using(cx, move |_| Ok(backend));
        assert!(matches!(this.shown_terminal().dest, Dest::Expected(_)));
    });
    until(&view, cx, "the first frame", |this| live(this).is_some());
    let first = view.read_with(cx, |this, _| live(this).unwrap_or_else(|| panic!("live")));
    for (command, moves) in [
        (Command::NewTab, true),
        (Command::Split, true),
        (Command::Focus(0), true),
        (Command::Orientation, false),
        (Command::ToggleZoom, false),
    ] {
        let (before, asked) = view.update(cx, |this, _| {
            let before = live(this).unwrap_or_else(|| panic!("live"));
            this.try_core_command(command)
                .unwrap_or_else(|e| panic!("command: {e}"));
            // As the input core does when the place changes: a composition
            // goes to its terminal after the command.
            this.send_input(&before, text("変換"))
                .unwrap_or_else(|why| panic!("{why:?}"));
            let shown = this.shown_terminal();
            assert!(shown.reach.contains(&before));
            let asked = match shown.dest {
                Dest::Expected(asked) => Some(asked),
                _ => None,
            };
            assert_eq!(asked.is_some(), moves);
            (before, asked)
        });
        until(&view, cx, "the answer", |this| live(this).is_some());
        view.update(cx, |this, _| {
            let now = live(this).unwrap_or_else(|| panic!("live"));
            assert_eq!(now != before, moves);
            if moves {
                let led = this.terminal.switch.led_to(asked.unwrap_or_default());
                assert_eq!(led, Some(&now));
            }
        });
        let crate::terminal::InputTarget::Pane(id) = before.target else {
            panic!("a pane");
        };
        until(&view, cx, "the composition", |_| {
            probe.lock().inputs.last().is_some_and(|(terminal, bytes)| {
                *terminal == id && bytes.as_slice() == "変換".as_bytes()
            })
        });
        probe.lock().inputs.clear();
    }
    // A tab that is not there: the wait ends, and nothing answered it.
    view.update(cx, |this, _| {
        this.try_core_command(Command::SelectTab("no such tab".into()))
            .unwrap_or_else(|e| panic!("command: {e}"));
        assert!(matches!(this.shown_terminal().dest, Dest::Expected(_)));
    });
    until(&view, cx, "the refusal", |this| live(this).is_some());
    view.read_with(cx, |this, _| {
        let asked = this.terminal.switch.newest().unwrap_or_default();
        assert_eq!(this.terminal.switch.led_to(asked), None);
        assert_ne!(live(this), Some(first.clone()));
    });
}

/// What the worker could not deliver is said, once.
#[gpui::test]
fn a_refusal_is_shown_to_the_person(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    let host = crate::core_mock::Host::default();
    let (backend, _receipts) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
    view.update(cx, |this, cx| {
        this.select_host_kind("sandbox", HerdrKind::Herdr2);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    until(&view, cx, "the first frame", |this| live(this).is_some());
    view.update(cx, |this, _| {
        assert!(this.actions.key_status.is_none());
        let gone = Target {
            target: crate::terminal::InputTarget::Pane("t99".into()),
            ..live(this).unwrap_or_else(|| panic!("live"))
        };
        this.send_input(&gone, text("lost"))
            .unwrap_or_else(|why| panic!("{why:?}"));
    });
    until(&view, cx, "the notice", |this| {
        this.actions.key_status.is_some()
    });
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal_status(), "Not typed: its terminal is gone");
    });
}
