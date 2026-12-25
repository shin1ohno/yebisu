//! Issue 2078: with the keyboard up in a compact window, open the menu, tap
//! another agent and type on. The keyboard request is app routing; that the
//! keyboard stays up is a device check.
use super::agent_menu::{H2_ROW, end_herdr2, focused, herdr2, middle, settle, wait_for};
use crate::app::Smoke;
use gpui::{Entity, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, px, size};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let position = middle(cx, selector);
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

/// Types `text` and returns the channel its bytes arrived on.
fn typed_on(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    receipts: &mpsc::Receiver<(u32, Vec<u8>)>,
    text: &str,
) -> u32 {
    wait_for(view, cx, "the terminal takes input", |this| {
        this.terminal.input.ready
    });
    while receipts.try_recv().is_ok() {}
    cx.simulate_input(text);
    let mut got = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while got.is_empty() && Instant::now() < deadline {
        settle(view, cx);
        got.extend(receipts.try_iter());
    }
    std::thread::sleep(Duration::from_millis(100));
    got.extend(receipts.try_iter());
    assert_eq!(got.len(), 1, "{text:?} did not arrive once: {got:?}");
    assert_eq!(got[0].1, text.as_bytes());
    got[0].0
}

#[gpui::test]
fn issue_2078_the_keyboard_follows_to_the_agent_opened_from_the_compact_menu(
    cx: &mut TestAppContext,
) {
    let (view, receipts, root, cx) = herdr2(cx, "compact-open");
    cx.simulate_resize(size(px(320.), px(834.)));
    cx.update(|window, _| window.activate_window());
    view.update_in(cx, |this, window, cx| {
        this.shell.fit.insets = Some(gpui::WindowInsets {
            ime: gpui::Edges {
                bottom: px(300.),
                ..gpui::Edges::default()
            },
            ..gpui::WindowInsets::default()
        });
        this.terminal_focus.focus(window, cx);
        cx.notify();
    });
    settle(&view, cx);
    let first = typed_on(&view, cx, &receipts, "a");
    let (records, recorded) = mpsc::sync_channel(4096);
    view.update(cx, |this, _| {
        this.observation = crate::observation::Observation::injected(records);
    });

    tap(cx, "shell-compact-menu");
    assert!(cx.debug_bounds("shell-compact-sidebar").is_some());
    tap(cx, H2_ROW);
    wait_for(&view, cx, "t2 focused", |this| {
        focused(this).as_deref() == Some("t2")
    });
    settle(&view, cx);
    assert!(
        cx.debug_bounds("shell-compact-sidebar").is_none(),
        "the menu still covers the terminal it opened"
    );
    let second = typed_on(&view, cx, &receipts, "x");
    assert_ne!(second, first, "x went to the terminal that was left");
    view.update_in(cx, |this, window, _| {
        assert!(this.terminal_focus.is_focused(window));
    });
    let asked = recorded
        .try_iter()
        .filter(|record| record["kind"] == "keyboard-request")
        .map(|record| record["reason"].as_str().unwrap_or_default().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(asked, ["switch-restore"]);
    end_herdr2(&view, cx, &root);
}

/// An agent of another space on the same host: that space's own server is
/// dialed, with neither a host change nor a navigation.
#[gpui::test]
fn issue_2078_the_menu_closes_for_a_row_of_another_space(cx: &mut TestAppContext) {
    const OTHER: &str = r"sidebar-core-agent-pro-dev-other\u{0}t2";
    let (view, left, root, cx) = herdr2(cx, "compact-other");
    cx.simulate_resize(size(px(320.), px(834.)));
    let listed = br#"["other",["c0ffee",[{"address":"t2","state":"live","name":"agent 2","status":{"state":"working","title":"Third"}}]]]
"#;
    let (peer, opened) = crate::core_mock::recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"))
            .publish_discovery(Some(&root), "pro-dev", listed)
            .unwrap_or_else(|e| panic!("catalog: {e}"));
        this.terminal.core_test_backend = Some(peer);
        cx.notify();
    });
    settle(&view, cx);
    tap(cx, "shell-compact-menu");
    assert!(cx.debug_bounds("shell-compact-sidebar").is_some());
    tap(cx, OTHER);
    let name = view.read_with(cx, |this, _| {
        this.terminal
            .core
            .as_ref()
            .map(|core| core.name().to_owned())
    });
    assert_eq!(name.as_deref(), Some("other"), "the tap dialed the space");
    settle(&view, cx);
    assert!(
        cx.debug_bounds("shell-compact-sidebar").is_none(),
        "the menu still covers the space it opened"
    );
    while left.try_recv().is_ok() {}
    typed_on(&view, cx, &opened, "x");
    assert!(
        left.try_recv().is_err(),
        "x went to the space that was left"
    );
    end_herdr2(&view, cx, &root);
}
