//! What the app reads off UIKit's text view (recordings F1 to F21).
use super::support::{Desk, terminal};
use crate::{app::Smoke, input_port::native::View};
use gpui::{EntityInputHandler as _, Modifiers, TestAppContext};

fn keys_down(desk: &mut Desk<'_>, keyed: usize) -> usize {
    desk.update(|this, window, _| {
        this.input_port.view = Some(View {
            responder: true,
            keyed,
            complete: true,
        });
        this.native_state(window)
            .map_or(9, |native| native.keys_down)
    })
}

#[gpui::test]
fn only_keys_pressed_since_the_app_is_active_are_down(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 1), 0, "it was down before");
    assert_eq!(keys_down(&mut desk, 0), 0);
    assert_eq!(keys_down(&mut desk, 2), 2);
    desk.cx.simulate_modifiers_change(Modifiers::command());
    assert_eq!(keys_down(&mut desk, 2), 1, "Command is no key");
    desk.cx.simulate_modifiers_change(Modifiers::none());

    // Command-Tab away and back: a release the ledger missed.
    desk.cx.deactivate_window();
    assert_eq!(keys_down(&mut desk, 1), 0);
    desk.cx.update(|window, _| window.activate_window());
    assert_eq!(keys_down(&mut desk, 1), 0);
    assert_eq!(keys_down(&mut desk, 2), 1);

    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = false);
    assert_eq!(keys_down(&mut desk, 2), 0, "no keyboard, no keys");
}

/// herdr-uikit asks for the marked text to route a press, once and before all
/// else (`view_class.rs` `pressesBegan`, `keys.rs` `route_press`), and is told
/// that there is none: the core hears of every key. UIKit's callbacks ask for
/// it as well and get the document's, also for a press nobody was told of.
#[gpui::test]
fn a_press_is_routed_as_if_nothing_were_marked(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 0), 0);
    let ledger = |this: &mut Smoke, keyed| {
        this.input_port.view = Some(View {
            responder: true,
            keyed,
            complete: true,
        });
    };
    let down = |key: &'static str| gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}")),
        is_held: false,
        prefer_character_input: false,
    };
    desk.mark("か");
    desk.update(|this, window, cx| {
        let marked = Some(0..1);
        // Two letters in one call, for the composing source.
        ledger(this, 2);
        for press in ["the first", "the second"] {
            assert_eq!(this.marked_text_range(window, cx), None, "{press}");
            assert!(this.input_ime_press(window, cx), "{press}");
        }
        assert_eq!(this.marked_text_range(window, cx), marked, "a callback");
        // An arrow is offered to the core, which passes it on.
        ledger(this, 3);
        assert_eq!(this.marked_text_range(window, cx), None);
        this.input_key_down(&down("left"), window, cx);
        assert_eq!(
            this.marked_text_range(window, cx),
            marked,
            "inside its press"
        );
        // Shift in the same call as its letter, or not known to be down.
        ledger(this, 4);
        this.input_modifiers_changed(&gpui::ModifiersChangedEvent::default(), window, cx);
        assert_eq!(this.marked_text_range(window, cx), None, "with a modifier");
        // Control-Space and the keys that have no name go to UIKit unasked. It
        // asks for the selection before it asks for what is marked, or has
        // marked something.
        ledger(this, 5);
        assert!(this.selected_text_range(false, window, cx).is_some());
        assert_eq!(this.marked_text_range(window, cx), marked, "a snapshot");
        ledger(this, 6);
        this.replace_and_mark_text_in_range(None, "か", None, window, cx);
        assert_eq!(this.marked_text_range(window, cx), marked, "a commit");
        // The place changes, and the block has not run: UIKit goes on with
        // the document it has.
        this.open_hosts(cx);
        this.sync_input(None, cx);
        assert_eq!(this.marked_text_range(window, cx), marked, "its callback");
        ledger(this, 7);
        assert_eq!(this.marked_text_range(window, cx), None, "a new press");
    });
}

/// A chord is offered to the app without the question. The letter that comes
/// in the same call is still routed.
#[gpui::test]
fn a_letter_beside_a_chord_is_routed(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 0), 0);
    desk.mark("か");
    desk.update(|this, window, cx| {
        this.input_port.view = Some(View {
            responder: true,
            keyed: 2,
            complete: true,
        });
        let chord = gpui::Keystroke::parse("ctrl-b").unwrap_or_else(|e| panic!("{e}"));
        let chord = gpui::KeyDownEvent {
            keystroke: chord,
            is_held: false,
            prefer_character_input: false,
        };
        this.input_key_down(&chord, window, cx);
        assert_eq!(this.marked_text_range(window, cx), None, "the letter");
        assert_eq!(this.marked_text_range(window, cx), Some(0..1), "a callback");
    });
}
