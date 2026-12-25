//! One palette close asks UIKit for the terminal's text responder once,
//! also when a switch was answered meanwhile (Simulator observation,
//! docs/ci-simulator.md "Palette idle stall"). The host sees the requests,
//! not UIKit's responder change.
use crate::{app::Smoke, input_target::Until};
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
        // field closes as "keyboard".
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
    view.read_with(cx, |this, _| {
        assert!(
            !this.actions.palette.is_open(),
            "{case}: palette still open"
        );
        assert!(
            this.terminal_has_keys(),
            "{case}: the terminal did not get its keys back"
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

/// A switch the person asked for is answered while the palette is open: the
/// close asks for the keyboard, not the switch as well.
#[gpui::test]
fn a_switch_answered_under_the_palette_shares_the_request_of_the_close(cx: &mut TestAppContext) {
    let (view, cx, wire) = super::support::connected(cx, false);
    view.update(cx, |this, _| {
        this.terminal
            .switch
            .ask(Until::Projection, std::time::Instant::now());
    });
    open(&view, cx, false);
    let recorded = record(&view, cx);
    view.update(cx, |this, cx| {
        let shown = crate::input_target::place(&this.terminal.live, this.terminal.link.generation)
            .map(|(target, _)| target);
        this.terminal.switch.end_projection(shown);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        keyboard_requests(&recorded).is_empty(),
        "a request while the palette had the keyboard"
    );
    view.read_with(cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        assert!(
            session.is_some_and(|session| !session.ended),
            "the terminal the person waited for ended the palette"
        );
    });
    close_by(&view, cx, "close");
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    assert_eq!(keyboard_requests(&recorded), ["palette-close"]);
    assert_terminal_has_the_keys(&view, cx, "switch");
    super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
}
