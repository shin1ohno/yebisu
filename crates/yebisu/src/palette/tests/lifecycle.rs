use gpui::{TestAppContext, px, size};

/// Another app in front, or the way back, takes nothing from the palette:
/// what was typed is still there, and nothing typed next reaches a shell.
#[gpui::test]
fn an_inactive_window_keeps_the_palette_and_its_query(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("background-");
        cx.run_until_parked();
        cx.deactivate_window();
        cx.run_until_parked();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.simulate_input("query");
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert!(this.actions.palette.is_open(), "core={core}: closed");
            assert_eq!(super::support::field(this).text(), "background-query");
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        super::support::assert_fresh_input(&view, cx, &wire, "background");
    }
}

/// Another terminal under the palette: it stays, says so, runs nothing, and
/// the next Return closes it. Only then does typing go to the terminal.
#[gpui::test]
fn another_terminal_under_the_palette_ends_it_without_closing_it(cx: &mut TestAppContext) {
    use crate::palette::view::ENDED;
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("Toggle Side");
        cx.run_until_parked();
        let (hidden, target) = view.update(cx, |this, cx| {
            let target = this.palette_owner().target;
            this.terminal.link.generation += 1;
            cx.notify();
            (this.actions.board_hidden, target)
        });
        assert!(target.is_some(), "fixture: no terminal under the palette");
        cx.run_until_parked();
        cx.simulate_input("bar");
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            let session = this.actions.palette.session.as_ref();
            assert!(
                session.is_some_and(|session| session.ended),
                "core={core}: {ENDED:?} was not said"
            );
            assert_eq!(super::support::field(this).text(), "Toggle Sidebar");
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update(cx, |this, _| {
            assert!(!this.actions.palette.is_open(), "core={core}: Return");
            assert_eq!(this.actions.board_hidden, hidden, "a command ran");
            this.terminal.link.generation -= 1;
        });
        super::support::assert_fresh_input(&view, cx, &wire, "Toggle");
    }
}

/// What is typed for the palette goes on in it when the window gets too small
/// for all of it: a shell would run it.
#[gpui::test]
fn a_small_window_keeps_the_palette(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        let full = cx.update(|window, _| window.viewport_size());
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let small = size(px(120.), px(120.));
        for (window, query) in [
            (full, "split"),
            (small, "splitsplit"),
            (full, "splitsplitsplit"),
        ] {
            cx.simulate_resize(window);
            cx.run_until_parked();
            cx.simulate_input("split");
            view.read_with(cx, |this, _| {
                assert!(this.actions.palette.is_open(), "closed by itself");
                assert_eq!(this.palette_query(), query);
            });
            let window = gpui::Bounds::new(gpui::Point::default(), window);
            for part in ["palette-field", "palette-close"] {
                let drawn = cx.debug_bounds(part);
                let drawn = drawn.unwrap_or_else(|| panic!("{part} is not drawn"));
                assert!(window.contains(&drawn.center()), "{part} at {drawn:?}");
            }
        }
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |this, _| assert!(!this.actions.palette.is_open()));
        super::support::assert_fresh_input(&view, cx, &wire, "split");
    }
}

#[gpui::test]
fn every_open_session_is_painted_or_retired(cx: &mut TestAppContext) {
    for core in [false, true] {
        for hosts in [false, true] {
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
                if hosts {
                    this.shell.hosts_sheet.open_list();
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

/// Hosted CI at 2e23a73 lost the first keys typed after a close while a
/// resize was in flight (a destination, but the surface not yet at the
/// requested size). Here the resize reply is held behind the publication
/// mailbox until every key has been typed, then the poll the app runs every
/// 33 ms delivers it.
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
                    this.terminal.destination().is_some() && !this.terminal.at_size(),
                    "core={core}: test requires a resize in flight at close: destination={} ready={}",
                    this.terminal.destination().is_some(),
                    this.terminal.at_size()
                );
                assert!(
                    this.terminal_has_keys(),
                    "core={core}: close during a resize left the terminal without its keys"
                );
            })
        });
        cx.run_until_parked();
        let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
        let Ok(held) = inbox.lock() else {
            panic!("core={core}: live state poisoned")
        };
        // A real resize request whose reply cannot be published yet.
        cx.simulate_resize(size(px(1100.), px(1000.)));
        cx.run_until_parked();
        view.update(cx, |this, _| {
            assert!(!this.terminal.at_size(), "core={core}: resize not held");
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
