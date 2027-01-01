//! The compose sheet in a window over a real connection: Herdr 1's wire peer
//! or Herdr 2's core peer. What counts is what the peer received.
use super::*;
use fixture::*;
use gpui::{EntityInputHandler, TestAppContext, TextInputConfiguration, point, px, size};

#[path = "compose_sheet_tests/copied.rs"]
mod copied;
#[path = "compose_sheet_tests/edges.rs"]
mod edges;
#[path = "compose_sheet_tests/field.rs"]
mod field;
#[path = "compose_sheet_tests/fixture.rs"]
mod fixture;
#[path = "compose_sheet_tests/media.rs"]
mod media;
#[path = "compose_sheet_tests/old_drafts.rs"]
mod old_drafts;
#[path = "compose_sheet_tests/photos.rs"]
mod photos;
#[path = "compose_sheet_tests/room.rs"]
mod room;
#[path = "compose_sheet_tests/send.rs"]
mod send;
#[path = "compose_sheet_tests/under_way.rs"]
mod under_way;

#[gpui::test]
fn one_tap_opens_and_one_tap_sends_a_paste_and_return(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        tap(cx, "shell-compose");
        assert!(view.read_with(cx, |this, _| this.compose_open()));
        type_text(&view, cx, "fix the test\nthen run it");
        assert_eq!(peer.received(&view, cx), [""; 0], "nothing before Send");
        press_return(&view, cx, true);
        tap(cx, "compose-send");
        assert!(!view.read_with(cx, |this, _| this.compose_open()));
        assert_eq!(
            peer.wait(&view, cx, 2),
            ["paste:fix the test\nthen run it", "key:enter"],
            "core {core}"
        );
        settle(&view, cx);
        view.read_with(cx, |this, _| {
            assert!(this.shell.compose.desk.drafts().is_empty());
            // A Herdr 2 poll writes its own status line.
            assert!(core || this.terminal.live.status == "Message sent");
        });
        // Typing goes on in the terminal.
        cx.simulate_input("x");
        assert_eq!(peer.wait(&view, cx, 1), ["text:x"], "core {core}");
    }
}

#[gpui::test]
fn no_key_or_text_reaches_the_terminal_while_the_sheet_is_open(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        open(&view, cx);
        for keys in ["a", "ctrl-c", "escape", "tab", "up", "backspace", "enter"] {
            cx.simulate_keystrokes(keys);
            if keys == "escape" {
                assert!(!view.read_with(cx, |this, _| this.compose_open()));
                open(&view, cx);
            }
        }
        cx.simulate_input("typed");
        assert_eq!(peer.received(&view, cx), [""; 0], "core {core}");
        assert!(text(&view, cx).contains("typed"));
    }
}

#[gpui::test]
fn close_keeps_the_draft_of_its_pane_and_discard_asks_first(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "half a thought");
    tap(cx, "compose-close");
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    assert!(view.read_with(cx, |this, _| this.compose_has_draft()));
    open(&view, cx);
    assert_eq!(text(&view, cx), "half a thought");
    // A tap beside the sheet closes it too.
    cx.simulate_click(point(px(20.), px(300.)), gpui::Modifiers::default());
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    open(&view, cx);
    assert_eq!(text(&view, cx), "half a thought");
    tap(cx, "compose-discard");
    assert_eq!(text(&view, cx), "half a thought", "the first tap asks");
    // Any other action takes the question back.
    type_text(&view, cx, "!");
    tap(cx, "compose-discard");
    assert_eq!(text(&view, cx), "half a thought!");
    tap(cx, "compose-discard");
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    open(&view, cx);
    assert_eq!(text(&view, cx), "");
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

#[gpui::test]
fn every_entry_point_opens_the_sheet(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, true);
    let opened = |cx: &mut gpui::VisualTestContext, what: &str| {
        assert!(view.read_with(cx, |this, _| this.compose_open()), "{what}");
        cx.simulate_keystrokes("cmd-e");
        assert!(!view.read_with(cx, |this, _| this.compose_open()), "{what}");
    };
    cx.simulate_keystrokes("cmd-e");
    opened(cx, "the shortcut");
    tap(cx, "shell-compose");
    opened(cx, "the status bar");
    cx.simulate_resize(size(px(340.), px(1000.)));
    cx.run_until_parked();
    tap(cx, "shell-compose");
    until(&view, cx, |this| this.compose_open());
    opened(cx, "the status line of a compact window");
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, "shell-overflow-item-Compose");
    opened(cx, "the overflow menu");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let compose = crate::native_menus::NativeCommand::named("compose");
            this.native_command_action(&compose, window, cx);
        })
    });
    opened(cx, "the menu bar");
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

#[gpui::test]
fn no_sheet_without_a_terminal_or_over_another_sheet(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let try_open = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |this, cx| this.open_compose(window, cx)));
        view.read_with(cx, |this, _| this.compose_open())
    };
    assert!(!try_open(cx));
    view.update(cx, |this, _| this.settings_modal = true);
    assert!(!try_open(cx));
}

#[gpui::test]
fn a_tap_while_the_pane_changes_opens_the_sheet_for_the_new_pane(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let changing = |boot: &str| crate::board::Navigation {
        boot: boot.into(),
        revision: u64::MAX,
        target: crate::board::Target::Agent("w2:p2".into()),
        request: "pane".into(),
    };
    view.update(cx, |this, _| {
        this.terminal.navigating = Some(changing("boot-v1"));
    });
    cx.update(|window, cx| view.update(cx, |this, cx| this.open_compose(window, cx)));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    view.update(cx, |this, cx| {
        this.terminal.navigating = None;
        cx.notify();
    });
    until(&view, cx, |this| this.compose_open());
    // An old tap opens nothing.
    cx.simulate_keystrokes("cmd-e");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    cx.run_until_parked();
    view.update(cx, |this, _| this.shell.compose.wanted = Some(0));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(4));
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
}

#[gpui::test]
fn the_sheet_stays_inside_every_window(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, &"a line of text\n".repeat(40));
    for (width, height) in [
        (1366., 1024.),
        (834., 1194.),
        (507., 1000.),
        (375., 667.),
        (1024., 420.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        let bounds = |cx: &mut gpui::VisualTestContext, name| {
            cx.debug_bounds(name)
                .unwrap_or_else(|| panic!("{name} at {width}x{height}"))
        };
        let sheet = bounds(cx, "compose-sheet");
        assert!(
            sheet.top() >= px(0.) && sheet.left() >= px(0.),
            "{width}x{height}: {sheet:?}"
        );
        assert!(sheet.right() <= px(width) && sheet.bottom() <= px(height));
        for part in [
            "compose-text",
            "compose-paste",
            "compose-return",
            "compose-send",
            "compose-close",
        ] {
            let part_bounds = bounds(cx, part);
            assert_eq!(
                part_bounds.intersect(&sheet),
                part_bounds,
                "{part} at {width}x{height}"
            );
            if part != "compose-text" {
                assert!(part_bounds.size.height >= px(44.), "{part}");
            }
        }
        let field = bounds(cx, "compose-text");
        let send = bounds(cx, "compose-send");
        assert!(!field.intersects(&send), "{width}x{height}");
    }
}

/// The key that a person can put on the key bar in Settings.
#[gpui::test]
fn the_compose_key_opens_the_sheet_and_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let press = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.press_key_band(crate::shell::key_band::Action::Compose, window, cx)
            })
        });
        cx.run_until_parked();
    };
    press(cx);
    assert!(view.read_with(cx, |this, _| this.compose_open()));
    // The key stays on the keyboard, and does nothing under the sheet.
    press(cx);
    type_text(&view, cx, "from a key");
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

/// The owner's other fields and the terminal keep today's keyboard.
#[gpui::test]
fn issue_1805_and_1498_only_the_message_field_gets_help_with_spelling(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let terminal = cx
        .update(|window, cx| view.update(cx, |this, cx| this.text_input_configuration(window, cx)));
    assert_eq!(terminal, TextInputConfiguration::default());
    let field = open(&view, cx);
    let compose = cx.update(|window, cx| {
        field.update(cx, |field, cx| field.text_input_configuration(window, cx))
    });
    assert!(compose.autocorrect && compose.suggestions);
    assert_eq!(compose.autocapitalize, gpui::Autocapitalize::Sentences);
    // UIKit corrects a word by replacing its range.
    type_text(&view, cx, "run teh test");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(Some(4..7), "the", window, cx)
        })
    });
    assert_eq!(text(&view, cx), "run the test");
    assert_eq!(peer.received(&view, cx), [""; 0]);
}
