//! #798: New space works from the keyboard while the hosts are checked and
//! after the list appears.
use super::*;
use crate::discard_recovery_tests as wire;
use gpui::{Entity, KeyDownEvent, Keystroke, PlatformInput, TestAppContext, VisualTestContext};

const A: &str = "sandbox";
const B: &str = "studio";

/// New space over a connected Herdr 1 terminal: host A has Herdr 1, B both.
fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, checking: bool) {
    view.update(cx, |this, cx| {
        this.open_new_space(cx);
        let chooser = chooser(this);
        // What is known of a host is offered while the check runs behind it
        // (issue 250): a host "before the check" is one nothing is known of.
        let known = if checking {
            vec![]
        } else {
            vec![HerdrKind::Herdr1]
        };
        chooser.hosts = vec![
            make_host(HostName::new(A), known),
            make_host(HostName::new(B), vec![HerdrKind::Herdr1, HerdrKind::Herdr2]),
        ];
        chooser.select_host(0);
        chooser.checking = checking;
    });
    cx.run_until_parked();
}

fn chooser(this: &mut Smoke) -> &mut Chooser {
    this.shell
        .herdr2
        .new_space
        .as_mut()
        .unwrap_or_else(|| panic!("New space is closed"))
}

fn held(cx: &mut VisualTestContext, name: &'static str) {
    let keystroke = Keystroke::parse(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: true,
                prefer_character_input: false,
            }),
            cx,
        )
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_798_new_space_keys_choose_and_create(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    let (client, receipts) =
        crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| wire::install(this, client));
    wire::wait_frame(&view, cx, wire::has_destination);
    cx.update(|window, cx| view.update(cx, |this, cx| wire::prepare(this, window, cx)));

    open(&view, cx, true);
    cx.simulate_keystrokes("enter");
    assert!(
        view.read_with(cx, |this, _| this.new_space_open()),
        "Return created a space before the host was checked"
    );
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |this, _| this.new_space_open()));

    open(&view, cx, false);
    let chosen = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let chooser = chooser(this);
            chooser
                .selection()
                .map(|(host, kind)| (host.to_owned(), kind))
        })
    };
    let expect = |host: &str, kind| Some((host.to_owned(), kind));
    cx.simulate_keystrokes("down");
    assert_eq!(chosen(&view, cx), expect(B, HerdrKind::Herdr2));
    cx.simulate_keystrokes("down");
    assert_eq!(
        chosen(&view, cx),
        expect(B, HerdrKind::Herdr2),
        "the end holds"
    );
    cx.simulate_keystrokes("tab");
    assert_eq!(chosen(&view, cx), expect(B, HerdrKind::Herdr1));
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(chosen(&view, cx), expect(B, HerdrKind::Herdr2));
    cx.simulate_keystrokes("up up");
    assert_eq!(chosen(&view, cx), expect(A, HerdrKind::Herdr1));
    held(cx, "down");
    assert_eq!(chosen(&view, cx), expect(A, HerdrKind::Herdr1), "a repeat");
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.terminal
            .link
            .handle
            .as_ref()
            .unwrap_or_else(|| panic!("handle"))
            .send_input(
                "boot-v1",
                "w1:p1",
                [sheprd_client::protocol::ClientPaneInputEvent::Paste(
                    "SH1-156-end".into(),
                )],
            )
            .unwrap_or_else(|e| panic!("fence: {e}"));
    });
    assert_eq!(wire::receive(&receipts, "w1:p1"), [], "a key leaked");

    let (mock, _wire) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("Herdr 2 peer: {e}"));
    view.update(cx, |this, _| this.terminal.core_test_backend = Some(mock));
    cx.simulate_keystrokes("down enter");
    view.read_with(cx, |this, _| {
        // This host has no layout, so the sheet may be back with that reason
        // already (#981).
        let sheet = this.shell.herdr2.new_space.as_ref();
        let refused = sheet.is_none_or(|sheet| sheet.error.is_some());
        assert!(refused, "Return did not create");
        assert_eq!(this.terminal.reconnect.target, B);
        assert!(this.terminal.core.is_some(), "Herdr 2 did not start on B");
    });
}

/// With no host chosen yet, the arrows start at an end of the list.
#[test]
fn issue_798_the_first_arrow_picks_an_end_of_the_list() {
    let hosts = || {
        ["a", "b", "c"]
            .map(|name| make_host(HostName::new(name), vec![HerdrKind::Herdr1]))
            .into()
    };
    let chooser = Chooser::new(hosts());
    assert_eq!(chooser.host_beside(true), Some(0));
    assert_eq!(chooser.host_beside(false), Some(2));
    assert_eq!(Chooser::new(Vec::new()).host_beside(true), None);
}

/// Return is still down when the terminal takes the keys back.
#[gpui::test]
fn issue_798_a_held_return_does_not_reach_the_terminal(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    let (backend, receipts) =
        crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("Herdr 2 peer: {e}"));
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(A.into(), "default".into(), None, cx)
            .unwrap_or_else(|e| panic!("start Herdr 2: {e}"));
    });
    wire::wait_frame(&view, cx, wire::has_destination);
    view.update(cx, |this, cx| {
        this.open_new_space(cx);
        let chooser = chooser(this);
        chooser.hosts = vec![make_host(HostName::new(A), vec![HerdrKind::Herdr2])];
        chooser.select_host(0);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    view.update(cx, |this, _| {
        // This host has no layout: the sheet comes back with that reason
        // (#981), maybe already, and is not what is tested here.
        let sheet = this.shell.herdr2.new_space.take();
        assert!(sheet.is_none_or(|sheet| sheet.error.is_some()));
        this.shell.herdr2.asked_space = None;
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            wire::prepare(this, window, cx);
            // The native client was retired: only the press itself is left.
            this.terminal.input.fresh_gesture();
        });
    });
    for _ in 0..3 {
        held(cx, "enter");
    }
    wire::wait_update(&view, cx, "no destination after Return", |this| {
        this.terminal.size = None;
        this.refresh_terminal_input();
        this.terminal.input.ready
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            use gpui::EntityInputHandler as _;
            this.terminal_focus.focus(window, cx);
            this.terminal.input.fresh_gesture();
            this.replace_text_in_range(None, "END", window, cx);
        });
    });
    let mut received = Vec::new();
    while !received.ends_with(b"END") {
        let (_, chunk) = receipts
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}, {received:?}"));
        received.extend(chunk);
    }
    assert_eq!(received, b"END");
}
