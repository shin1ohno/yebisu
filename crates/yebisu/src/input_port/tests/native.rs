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

/// herdr-uikit asks for the marked text to route a press, once and first. For
/// UIKit's callbacks it asks as well. After a change of place the two answers
/// differ until the block ran: UIKit still edits the text of the place before.
#[gpui::test]
fn a_press_is_not_routed_by_the_composition_of_the_place_before(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = true);
    assert_eq!(keys_down(&mut desk, 0), 0);
    let press = |this: &mut Smoke, keyed| {
        this.input_port.view = Some(View {
            responder: true,
            keyed,
            complete: true,
        });
    };
    desk.mark("か");
    desk.uikit_holds("か");
    desk.update(|this, window, cx| {
        // At the cursor: the press is the input source's, untold.
        press(this, 1);
        assert_eq!(this.marked_text_range(window, cx), Some(0..1), "routing");
        assert_eq!(this.marked_text_range(window, cx), Some(0..1), "callback");
        // The place changes under it, and the block has not run.
        this.open_hosts(cx);
        this.sync_input(None, cx);
        assert_eq!(
            this.marked_text_range(window, cx),
            Some(0..1),
            "its callback"
        );
        press(this, 2);
        assert_eq!(this.marked_text_range(window, cx), None, "a new press");
        assert_eq!(this.marked_text_range(window, cx), Some(0..1), "a callback");
        // Its modifier is in the same call, or was not known to be down.
        press(this, 3);
        let shift = gpui::ModifiersChangedEvent::default();
        this.input_modifiers_changed(&shift, window, cx);
        assert_eq!(this.marked_text_range(window, cx), None, "with a modifier");
        // Two presses that come in one call.
        press(this, 5);
        assert_eq!(this.marked_text_range(window, cx), None);
        assert_eq!(this.marked_text_range(window, cx), None);
        assert_eq!(this.marked_text_range(window, cx), Some(0..1));
    });
    assert_eq!(
        desk.update(|this, window, cx| this.marked_text_range(window, cx)),
        None,
        "the block ran"
    );
    assert_eq!(desk.received(), ["w1:p1:か"]);
}
