//! What a hurried person does: holds a key, taps twice, sends while the
//! connection comes back, or opens the sheet from a place that is in use.
use super::*;
use gpui::{KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, VisualTestContext};

fn stroke(keys: &'static str) -> Keystroke {
    Keystroke::parse(keys).unwrap_or_else(|error| panic!("{keys}: {error}"))
}

/// A key that stays down long enough to repeat, and its release.
fn hold(cx: &mut VisualTestContext, keys: &'static str) {
    let keystroke = stroke(keys);
    for repeat in 0..4 {
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: repeat > 0,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    }
    cx.simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
}

#[gpui::test]
fn a_held_command_return_sends_once_and_no_return_follows(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        open(&view, cx);
        type_text(&view, cx, "once");
        press_return(&view, cx, true);
        hold(cx, "cmd-enter");
        assert_eq!(
            peer.wait(&view, cx, 2),
            ["paste:once", "key:enter"],
            "core {core}"
        );
        // The next press of the key is the person's own.
        cx.simulate_keystrokes("enter");
        assert_eq!(peer.wait(&view, cx, 1), ["key:enter"], "core {core}");
    }
}

/// Command can go up before Return does.
#[gpui::test]
fn a_return_that_is_still_down_after_send_is_not_typed(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "once");
    press_return(&view, cx, true);
    cx.simulate_keystrokes("cmd-enter");
    for _ in 0..3 {
        cx.simulate_event(KeyDownEvent {
            keystroke: stroke("enter"),
            is_held: true,
            prefer_character_input: false,
        });
    }
    assert_eq!(peer.wait(&view, cx, 2), ["paste:once", "key:enter"]);
}

#[gpui::test]
fn a_held_escape_closes_the_sheet_and_interrupts_no_agent(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "later");
    cx.simulate_event(KeyDownEvent {
        keystroke: stroke("escape"),
        is_held: false,
        prefer_character_input: false,
    });
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    // UIKit retired the old text client while the key is still down.
    view.update(cx, |this, _| this.terminal.input.fresh_gesture());
    cx.simulate_event(KeyDownEvent {
        keystroke: stroke("escape"),
        is_held: true,
        prefer_character_input: false,
    });
    assert_eq!(peer.received(&view, cx), [""; 0]);
    cx.simulate_event(KeyUpEvent {
        keystroke: stroke("escape"),
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(peer.wait(&view, cx, 1), ["key:esc"], "a new press");
}

#[gpui::test]
fn a_held_shortcut_opens_the_sheet_once(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    hold(cx, "cmd-e");
    assert!(view.read_with(cx, |this, _| this.compose_open()));
    assert_eq!(text(&view, cx), "");
    hold(cx, "cmd-e");
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

fn disconnect(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> u64 {
    view.update(cx, |this, _| {
        let generation = this.terminal.link.reset();
        this.terminal.live.connected = false;
        generation
    })
}

fn connect(view: &Entity<Smoke>, cx: &mut VisualTestContext, generation: u64) -> Peer {
    let (client, messages) =
        crate::mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.terminal.link.install(generation, Ok(client));
    });
    Peer::new(Wire::Legacy(messages))
}

/// The link ends, and a new one reaches the same server.
pub(super) fn reconnect(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Peer {
    let generation = disconnect(view, cx);
    tick(view, cx);
    connect(view, cx, generation)
}

/// The app comes back from the background, and the person taps Send before
/// the connection is there again.
#[gpui::test]
fn a_message_sent_while_the_connection_comes_back_goes_to_its_pane(cx: &mut TestAppContext) {
    let (view, cx, _old) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "still me");
    press_return(&view, cx, false);
    let generation = disconnect(&view, cx);
    tap(cx, "compose-send");
    tick(&view, cx);
    let peer = connect(&view, cx, generation);
    assert_eq!(peer.wait(&view, cx, 1), ["paste:still me"]);
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.shell.compose.desk.drafts().is_empty()));
}

/// Find is the only other field that leaves the button in reach.
#[gpui::test]
fn the_button_works_while_find_is_open(cx: &mut TestAppContext) {
    let (client, messages) = crate::find::peer::connect().unwrap_or_else(|error| panic!("{error}"));
    let (view, cx, peer) = connected_by(cx, client, messages);
    until(&view, cx, |this| {
        crate::find_view::available(&this.terminal)
    });
    view.update_in(cx, |this, window, cx| this.open_find(window, cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.find.is_some()));
    tap(cx, "shell-compose");
    until(&view, cx, |this| this.compose_open());
    assert!(view.read_with(cx, |this, _| this.find.is_none()));
    type_text(&view, cx, "found it");
    press_return(&view, cx, false);
    tap(cx, "compose-send");
    // UIKit replaces the text view of the search field.
    view.update_in(cx, |this, window, _| {
        this.refresh_terminal_input();
        this.controlled_find_retirement(window);
    });
    assert_eq!(peer.wait(&view, cx, 1), ["paste:found it"]);
}

#[gpui::test]
fn settings_open_in_place_of_the_sheet_and_keep_the_draft(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    view.update(cx, |this, _| this.actions.herdr_prefix = true);
    open(&view, cx);
    type_text(&view, cx, "half");
    cx.simulate_keystrokes("cmd-,");
    view.read_with(cx, |this, _| {
        assert!(this.settings_modal);
        assert!(!this.compose_open(), "two sheets at once");
        assert_eq!(this.shell.compose.desk.drafts().len(), 1);
    });
    view.update_in(cx, |this, window, cx| this.end_settings_modal(window, cx));
    cx.run_until_parked();
    open(&view, cx);
    assert_eq!(text(&view, cx), "half");
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

/// A tap beside the sheet closes it in the middle of a word.
#[gpui::test]
fn issue_2090_a_japanese_word_in_a_closed_sheet_is_not_typed(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    mark(&view, cx, "にほん");
    cx.simulate_click(point(px(20.), px(300.)), Modifiers::default());
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    cx.simulate_keystrokes("shift-a");
    view.update_in(cx, |this, window, cx| {
        this.replace_text_in_range(None, "日本", window, cx);
    });
    assert_eq!(peer.received(&view, cx), [""; 0]);
    open(&view, cx);
    assert_eq!(text(&view, cx), "にほん");
}

/// Settings comes up in the middle of a word. UIKit commits the word late, to
/// the terminal's text client.
#[gpui::test]
fn issue_2090_settings_over_a_japanese_word_type_nothing(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "直して");
    mark(&view, cx, "にほん");
    view.update_in(cx, |this, window, cx| this.begin_settings_modal(window, cx));
    cx.run_until_parked();
    view.update_in(cx, |this, window, cx| this.end_settings_modal(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("shift-a");
    view.update_in(cx, |this, window, cx| {
        this.replace_text_in_range(None, "日本", window, cx);
    });
    assert_eq!(peer.received(&view, cx), [""; 0]);
    open(&view, cx);
    assert_eq!(text(&view, cx), "直してにほん");
}

/// The question that Discard asks is for exactly this finger.
#[gpui::test]
fn a_double_tap_on_discard_deletes_nothing(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "an hour of work");
    let discard = cx
        .debug_bounds("compose-discard")
        .unwrap_or_else(|| panic!("no Discard"));
    for _ in 0..3 {
        cx.simulate_click(discard.center(), Modifiers::default());
    }
    assert_eq!(text(&view, cx), "an hour of work");
    tap(cx, "compose-discard");
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    assert!(!view.read_with(cx, |this, _| this.compose_has_draft()));
}

/// A second tap on Send comes when the sheet is gone. What is under the
/// finger then is Return, or another button of the status line.
#[gpui::test]
fn a_double_tap_on_send_presses_nothing_under_the_sheet(cx: &mut TestAppContext) {
    for width in [340., 834., 1200.] {
        let (view, cx, peer) = connected(cx, false);
        cx.simulate_resize(size(px(width), px(1000.)));
        cx.run_until_parked();
        open(&view, cx);
        type_text(&view, cx, "once");
        press_return(&view, cx, true);
        let send = cx
            .debug_bounds("compose-send")
            .unwrap_or_else(|| panic!("no Send"));
        for corner in [send.center(), send.origin + point(px(3.), px(41.))] {
            if view.read_with(cx, |this, _| this.compose_open()) {
                tap(cx, "compose-send");
            }
            cx.simulate_click(corner, Modifiers::default());
        }
        view.read_with(cx, |this, _| {
            assert!(!this.actions.palette.is_open(), "{width}");
            assert!(!this.compose_open(), "{width}");
            assert!(!this.shell.frame.overflow_open, "{width}");
        });
        assert_eq!(
            peer.wait(&view, cx, 2),
            ["paste:once", "key:enter"],
            "{width}"
        );
        // A tap after that is a new one.
        tap(cx, "shell-compose");
        assert!(view.read_with(cx, |this, _| this.compose_open()), "{width}");
    }
}

/// A second tap on Compose, in the status bar or in the menu, comes when the
/// sheet is open: it neither closes the sheet nor presses one of its buttons.
#[gpui::test]
fn a_double_tap_on_compose_leaves_the_sheet_open(cx: &mut TestAppContext) {
    for (width, button) in [
        (340., "shell-compose"),
        (834., "shell-compose"),
        (1200., "shell-compose"),
        (834., "shell-overflow-item-Compose"),
    ] {
        let (view, cx, peer) = connected(cx, false);
        cx.simulate_resize(size(px(width), px(1000.)));
        cx.run_until_parked();
        if button != "shell-compose" {
            view.update(cx, |this, cx| {
                this.shell.frame.overflow_open = true;
                cx.notify();
            });
            cx.run_until_parked();
        }
        let at = cx
            .debug_bounds(button)
            .unwrap_or_else(|| panic!("no {button}"))
            .center();
        cx.simulate_click(at, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        let open = |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.compose_open());
        assert!(open(cx), "{button} {width}: the second tap");
        assert_eq!(peer.received(&view, cx), [""; 0], "{button} {width}");
        // Beside the sheet a later tap puts it away as before.
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        cx.run_until_parked();
        cx.simulate_click(point(px(2.), px(2.)), Modifiers::default());
        cx.run_until_parked();
        assert!(!open(cx), "{button} {width}: a tap of its own");
    }
}
