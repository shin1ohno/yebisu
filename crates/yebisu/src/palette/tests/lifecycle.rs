use gpui::{TestAppContext, px, size};

#[gpui::test]
fn inactive_palette_defers_restore_until_the_terminal_is_ready(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("background-query");
        cx.run_until_parked();
        cx.deactivate_window();
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.reconcile_palette(window, cx);
                assert!(!this.actions.palette.is_open());
                assert!(
                    this.terminal.restore_keys,
                    "inactive close must schedule input restore"
                );
                this.terminal.input.detach();
                this.restore_pending_terminal_keys(window, cx);
                assert!(
                    this.terminal.restore_keys,
                    "inactive window consumed the pending restore"
                );
            });
        });
        view.update(cx, |this, _| {
            let Ok(mut live) = this.terminal.link.inbox.lock() else {
                panic!("live state poisoned")
            };
            live.connected = false;
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.is_window_active());
            view.update(cx, |this, cx| {
                this.refresh_terminal_input();
                assert!(
                    !this.terminal.input.ready,
                    "test requires an unavailable destination"
                );
                this.restore_pending_terminal_keys(window, cx);
                assert!(
                    this.terminal.restore_keys,
                    "unavailable terminal consumed the pending restore"
                );
                let Ok(mut live) = this.terminal.link.inbox.lock() else {
                    panic!("live state poisoned")
                };
                live.connected = true;
                drop(live);
                this.terminal.size = None;
                this.refresh_terminal_input();
                assert!(this.terminal.input.ready, "inbox has a ready destination");
                this.terminal.live.connected = false;
                this.restore_pending_terminal_keys(window, cx);
                assert!(
                    this.terminal.restore_keys,
                    "stale displayed connection consumed restore"
                );
                this.terminal.live.connected = true;
                this.restore_pending_terminal_keys(window, cx);
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            assert!(
                this.terminal_focus.is_focused(window),
                "core={core}: terminal did not regain focus: active={} open={} ready={} connected={} pending={} fenced={} retiring={} reason={:?}",
                window.is_window_active(), this.terminal.open, this.terminal.input.ready,
                this.terminal.live.connected, this.terminal.restore_keys,
                this.terminal.input.requires_gesture(), this.actions.palette.retiring.is_some(), this.retirement.reason
            );
            assert!(
                !this.terminal.restore_keys,
                "core={core}: restore was not consumed after readiness"
            );
        });
        super::support::assert_fresh_input(&view, cx, &wire, "background-query");
    }
}

fn small_viewport_closes(cx: &mut TestAppContext, core: bool) {
    let (view, cx, wire) = super::support::connected(cx, core);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_some(),
        "palette did not open"
    );
    cx.simulate_resize(size(px(120.), px(120.)));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_none(),
        "unusable viewport left palette mounted"
    );
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(
            state["open"], false,
            "unusable viewport retained a session: {state}"
        );
    });
    assert!(!wire.observed_contains("palette-only-query"));
}

#[gpui::test]
fn unusable_viewport_retires_session(cx: &mut TestAppContext) {
    small_viewport_closes(cx, false);
    small_viewport_closes(cx, true);
}

#[gpui::test]
fn every_open_session_is_painted_or_retired(cx: &mut TestAppContext) {
    for core in [false, true] {
        for changed_owner in [false, true] {
            let (view, cx, _wire) = super::support::connected(cx, core);
            cx.simulate_keystrokes("cmd-shift-p");
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["open"], true, "{state}");
                assert_eq!(state["session"], state["painted_session"], "{state}");
                assert_eq!(state["field_focused"], true, "{state}");
            });
            view.update(cx, |this, cx| {
                if changed_owner {
                    this.board.selection = this.board.selection.wrapping_add(1);
                } else {
                    this.settings_modal = true;
                }
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["open"], false, "orphaned session: {state}");
            });
            assert!(cx.debug_bounds("action-palette").is_none());
        }
    }
}
