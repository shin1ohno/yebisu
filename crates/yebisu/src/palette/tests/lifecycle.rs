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
                super::support::refresh_to_ready(this);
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

/// Hosted CI at 2e23a73 lost the first keys typed after a close: the palette
/// closed while a resize was in flight (a destination, but the surface not
/// yet at the requested size), the restore waited for `ready`, and the
/// unfocused terminal had no text client for the keys. Here the resize reply
/// is held behind the publication mailbox until every key has been typed,
/// then the poll the app runs every 33 ms delivers it.
#[gpui::test]
fn close_during_a_resize_queues_the_first_keys_in_order(cx: &mut TestAppContext) {
    use std::time::{Duration, Instant};
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("palette-field").is_some(),
            "core={core}: palette field not painted"
        );
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                // A requested size the published surface does not have yet;
                // the close runs before any paint can request another.
                let Some(mut requested) = this.terminal.size else {
                    panic!("core={core}: no painted size")
                };
                requested.surface_size.cols = requested.surface_size.cols.saturating_add(1);
                this.terminal.size = Some(requested);
                this.close_palette(window, cx);
                // Read before any later render can restore the keys.
                assert!(!this.actions.palette.is_open(), "core={core}: still open");
                assert!(
                    this.terminal.input.destination.is_some() && !this.terminal.input.ready,
                    "core={core}: test requires a resize in flight at close: destination={} ready={}",
                    this.terminal.input.destination.is_some(),
                    this.terminal.input.ready
                );
                assert!(
                    this.terminal_focus.is_focused(window),
                    "core={core}: close during a resize left the terminal without its keys"
                );
            })
        });
        view.update(cx, |this, _| this.controlled_text_retirement());
        cx.run_until_parked();
        let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
        let Ok(held) = inbox.lock() else {
            panic!("core={core}: live state poisoned")
        };
        // A real resize request whose reply cannot be published yet.
        cx.simulate_resize(size(px(1100.), px(1000.)));
        crate::terminal_view::settle::settled(cx);
        view.update(cx, |this, _| {
            // The last sync before the mailbox closed saw the old surface.
            this.terminal
                .input
                .sync(&held, this.terminal.link.generation, this.terminal.size);
            assert!(!this.terminal.input.ready, "core={core}: resize not held");
        });
        cx.simulate_input("palette-sentinel");
        cx.simulate_input("palette-fifo-fence");
        let mut received = String::new();
        wire.drain_text(&mut received);
        assert!(
            !received.contains("palette"),
            "core={core}: input overtook the held resize: {received:?}"
        );
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !received.contains("palette-fifo-fence") {
            view.update(cx, |this, cx| this.poll_terminal(cx));
            cx.run_until_parked();
            wire.drain_text(&mut received);
            assert!(
                Instant::now() < deadline,
                "core={core}: queued input never left: {received:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            received
                .matches("palette-sentinelpalette-fifo-fence")
                .count(),
            1,
            "core={core}: first keys lost or reordered: {received:?}"
        );
    }
}
