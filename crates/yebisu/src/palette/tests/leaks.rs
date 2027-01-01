//! What opening and closing the palette sends to the host: nothing. Everything
//! that any pane or popup of the host received is compared, whatever it is.
use super::watch::{Ledger, Wrong, ensure};
use crate::{
    actions::availability_tests::rig::Rig, find::closing_press::TEST_OLDEST_HOLD, palette::Entry,
};
use gpui::{TestAppContext, point, px};
use std::time::Duration;

/// Opens the palette without a key or a tap.
fn open(rig: &mut Rig) {
    rig.cx.update(|window, cx| {
        rig.view.update(cx, |this, cx| {
            this.toggle_palette_from(window, cx, Entry::Menu)
                .unwrap_or_else(|error| panic!("the palette does not open: {error}"));
        })
    });
    rig.draw();
}

fn close(rig: &mut Rig) {
    rig.cx.update(|window, cx| {
        rig.view
            .update(cx, |this, cx| this.close_palette(window, cx));
    });
    rig.draw();
}

/// Half a cycle by the finger. The other half is a call, so whatever the host
/// gets comes from the tap.
struct Tap {
    items: [&'static str; 2],
    name: &'static str,
    open: fn(&mut Rig),
    close: fn(&mut Rig),
}

const TAPS: [Tap; 4] = [
    Tap {
        items: ["pal/4.27", "pal/4.33"],
        name: "opened from the overflow menu",
        open: |rig| {
            rig.click_on("shell-more");
            rig.click_on("shell-overflow-item-Command palette");
        },
        close,
    },
    Tap {
        items: ["pal/4.28", "pal/4.34"],
        name: "opened with Shortcuts in the status bar",
        open: |rig| rig.click_on("shell-status-shortcuts"),
        close,
    },
    Tap {
        items: ["pal/4.30", "pal/4.36"],
        name: "closed with the close control",
        open,
        close: |rig| rig.click_on("palette-close"),
    },
    Tap {
        items: ["pal/4.31", "pal/4.37"],
        name: "closed with a tap outside the panel",
        open,
        close: |rig| {
            let grid = rig
                .view
                .read_with(rig.cx, |this, _| this.terminal.geometry.grid);
            let at = point(grid.right() - px(3.), grid.center().y);
            let panel = rig.painted("action-palette").unwrap_or_default();
            assert!(!panel.contains(&at), "{at:?} is inside the panel {panel:?}");
            rig.click(at);
        },
    },
];

#[gpui::test]
fn opening_and_closing_send_nothing_to_the_host(cx: &mut TestAppContext) {
    let mut wrong = Wrong::default();
    for (herdr2, at) in [(false, 0), (true, 1)] {
        let mut rig = Rig::on(cx, herdr2);
        let rig = &mut rig;
        let mut host = Ledger::default();
        host.until(rig, "begin-marker");
        for tap in &TAPS {
            let case = format!("Herdr 2: {herdr2}, {}", tap.name);
            (tap.open)(rig);
            rig.assert_palette(true, &format!("{}: {case}", tap.items[at]));
            (tap.close)(rig);
            rig.assert_palette(false, &format!("{}: {case}", tap.items[at]));
            rig.ready();
            let (got, _) = host.until(rig, "end-marker");
            let silent = ensure(got.is_empty(), || {
                format!("before `end-marker` the host got {got:?}")
            });
            wrong.note(&[tap.items[at]], &case, silent);
        }
    }
    wrong.end();
}

/// The window's press ledger (herdr-uikit) still holds the press that closed
/// the palette, or nothing that is older than a press of now.
fn ledger(held: bool) {
    let oldest = if held {
        Duration::from_secs(3600)
    } else {
        Duration::ZERO
    };
    TEST_OLDEST_HOLD.with(|hold| hold.set(Some(oldest)));
}

/// d20: closing retires the native text view, and the new one can deliver the
/// key that the hand still holds as a new press (find/closing_press.rs). It
/// stays with the app until the hand lets go; the next press is the
/// terminal's, once.
#[gpui::test]
fn a_closing_key_delivered_again_reaches_nothing(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (herdr2, report_all) in [(false, false), (false, true), (true, false), (true, true)] {
        for (key, command) in [("escape", false), ("enter", true)] {
            let case = format!("{key}, Herdr 2: {herdr2}, report-all {report_all}");
            ledger(false);
            let mut rig = Rig::reporting(cx, herdr2, report_all);
            let rig = &mut rig;
            let mut host = Ledger::default();
            host.until(rig, "begin-marker");
            rig.press_keys(key);
            let (fresh, _) = host.until(rig, "fresh-marker");
            assert!(!fresh.is_empty(), "{case}: a press reaches nothing");
            rig.open_palette(&case);
            if command {
                rig.find_row("toggle_sidebar");
            }
            rig.key_down(key, false);
            ledger(true);
            rig.assert_palette(false, &case);
            rig.ready();
            // Held, delivered again, and held on.
            for held in [true, false, true, false] {
                rig.key_down(key, held);
            }
            rig.key_up(key);
            let (got, _) = host.until(rig, "held-marker");
            if !got.is_empty() {
                wrong.push(format!("{case}: the held key arrived as {got:?}"));
            }
            ledger(false);
            rig.press_keys(key);
            let (got, _) = host.until(rig, "end-marker");
            if got != fresh {
                wrong.push(format!("{case}: the next press is {got:?}, not {fresh:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "d20\n{}", wrong.join("\n"));
}

/// The release of the key that closed the palette asks UIKit once more, as it
/// refused while the key was down. Without that the next key would be lost.
#[gpui::test]
fn the_release_of_a_closing_key_asks_for_the_text_view_again(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        for (key, command) in [("escape", false), ("enter", true)] {
            let case = format!("{key}, Herdr 2: {herdr2}");
            let mut rig = Rig::on(cx, herdr2);
            rig.open_palette(&case);
            if command {
                rig.find_row("toggle_sidebar");
            }
            assert!(rig.release_asks_again(key), "{case}: nobody asks");
            rig.assert_palette(false, &case);
        }
    }
}
