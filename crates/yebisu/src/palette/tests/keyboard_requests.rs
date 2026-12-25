//! One palette close asks UIKit for the terminal's text responder once.
//! Before, the close asked ("palette-close") and left a pending restore that
//! the next render ran as a second request ("switch-restore"), both in one
//! turn (Simulator observation, docs/ci-simulator.md "Palette idle stall").
//! The host sees the requests, not UIKit's responder change.
use crate::{app::Smoke, board::Navigation, board::Target};
use gpui::{Entity, TestAppContext, VisualTestContext, px};
use std::sync::mpsc;

/// Every way the palette closes in front of a usable terminal, by the
/// `last_close` reason it records.
const CLOSE_PATHS: [&str; 6] = [
    "close",
    "keyboard",
    "toggle",
    "close-button",
    "outside",
    "command",
];

fn record(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> mpsc::Receiver<serde_json::Value> {
    let (records, recorded) = mpsc::sync_channel(1 << 16);
    view.update(cx, |this, _| {
        this.observation = crate::observation::Observation::injected(records);
    });
    recorded
}

fn keyboard_requests(recorded: &mpsc::Receiver<serde_json::Value>) -> Vec<String> {
    recorded
        .try_iter()
        .filter(|record| record["kind"] == "keyboard-request")
        .map(|record| record["reason"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, core: bool) {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(
            state["open"], true,
            "core={core}: palette not open: {state}"
        );
        assert_eq!(state["field_focused"], true, "core={core}: {state}");
    });
}

fn close_by(view: &Entity<Smoke>, cx: &mut VisualTestContext, path: &str) {
    match path {
        "close" => {
            cx.update(|window, cx| view.update(cx, |this, cx| this.close_palette(window, cx)))
        }
        "keyboard" => cx.simulate_keystrokes("escape"),
        // The native menu, status bar and prefix entries toggle; ⌘⇧P in the
        // focused field closes as "keyboard".
        "toggle" => cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                assert!(this.toggle_palette(window, cx).is_ok(), "toggle refused");
            })
        }),
        "close-button" => {
            let Some(close) = cx.debug_bounds("palette-close") else {
                panic!("close button not painted")
            };
            cx.simulate_click(close.center(), gpui::Modifiers::none());
        }
        "outside" => {
            let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
            let at = gpui::point(grid.right() - px(3.), grid.center().y);
            cx.simulate_click(at, gpui::Modifiers::none());
        }
        "command" => {
            cx.simulate_input("Toggle Sidebar");
            cx.run_until_parked();
            cx.simulate_keystrokes("enter");
        }
        other => panic!("unknown close path {other}"),
    }
    cx.run_until_parked();
}

fn assert_terminal_has_the_keys(view: &Entity<Smoke>, cx: &mut VisualTestContext, case: &str) {
    cx.update(|window, cx| {
        let this = view.read(cx);
        assert!(
            !this.actions.palette.is_open(),
            "{case}: palette still open"
        );
        assert!(
            this.terminal_focus.is_focused(window),
            "{case}: the terminal did not get its focus back"
        );
        assert!(
            !this.terminal.restore_keys,
            "{case}: a restore is still pending after the close"
        );
    });
}

#[gpui::test]
fn each_close_path_requests_the_keyboard_once_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        for path in CLOSE_PATHS {
            let case = format!("core={core} path={path}");
            let (view, cx, wire) = super::support::connected(cx, core);
            open(&view, cx, core);
            let recorded = record(&view, cx);
            close_by(&view, cx, path);
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["last_close"], path, "{case}: {state}");
            });
            // Later renders must not ask again.
            for _ in 0..3 {
                view.update(cx, |_, cx| cx.notify());
                cx.run_until_parked();
            }
            assert_eq!(
                keyboard_requests(&recorded),
                ["palette-close"],
                "{case}: one close must request the terminal keyboard exactly once"
            );
            assert_terminal_has_the_keys(&view, cx, &case);
            super::support::assert_fresh_input(&view, cx, &wire, "Toggle Sidebar");
        }
    }
}

/// A switch that finished while the palette owned the keys left its restore
/// pending; the close performs it, with one request.
#[gpui::test]
fn a_close_that_also_restores_a_pending_switch_requests_once(cx: &mut TestAppContext) {
    for core in [false, true] {
        let case = format!("core={core}");
        let (view, cx, wire) = super::support::connected(cx, core);
        open(&view, cx, core);
        let recorded = record(&view, cx);
        view.update(cx, |this, cx| {
            this.terminal.restore_keys = true;
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            keyboard_requests(&recorded).is_empty(),
            "{case}: the restore ran while the palette owned the keys"
        );
        close_by(&view, cx, "close");
        for _ in 0..3 {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        assert_eq!(
            keyboard_requests(&recorded),
            ["palette-close"],
            "{case}: the close and the pending switch restore must share one request"
        );
        assert_terminal_has_the_keys(&view, cx, &case);
        super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
    }
}

/// Herdr 1: a close while a switch is still navigating has no destination
/// to give back, so it leaves the restore pending; the navigation's end
/// then asks once.
#[gpui::test]
fn a_close_during_a_navigation_leaves_one_request_for_its_end(cx: &mut TestAppContext) {
    let (view, cx, wire) = super::support::connected(cx, false);
    open(&view, cx, false);
    let recorded = record(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.navigating = Some(Navigation {
                boot: String::new(),
                revision: 0,
                target: Target::Command,
                request: "switch-1".into(),
            });
            this.terminal.input.detach();
            this.close_palette(window, cx);
            assert!(
                this.terminal.restore_keys,
                "the close dropped the pending restore"
            );
        })
    });
    cx.run_until_parked();
    assert!(
        keyboard_requests(&recorded).is_empty(),
        "a close without a destination requested the keyboard"
    );
    view.update(cx, |this, cx| {
        this.terminal.live.failed_request = Some("switch-1".into());
        crate::board::finish_navigation(&mut this.terminal);
        assert!(this.terminal.navigating.is_none());
        cx.notify();
    });
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    assert_eq!(keyboard_requests(&recorded), ["switch-restore"]);
    assert_terminal_has_the_keys(&view, cx, "navigation");
    super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
}

/// CI run 51772692873: a repaint asked for a new size before the last key, and
/// that key was held for a poll the test never ran.
#[gpui::test]
fn a_key_typed_while_the_terminal_resizes_arrives_once(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_input("resize-fenc");
        cx.simulate_resize(gpui::size(px(1100.), px(900.)));
        cx.simulate_input("e");
        let received = super::support::wait_for_text(&view, cx, &wire, "resize-fence");
        assert_eq!(received.matches("resize-fence").count(), 1, "core={core}");
    }
}
