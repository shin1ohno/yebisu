//! A press at the moment the connection's reader holds its mailbox: Herdr is
//! asked at the next poll, not declared unable to say where an address ends.
use super::{
    tap::{command, connected, press, settle_open, target},
    touch,
};
use crate::terminal_links::{Refusal, qa, touch::Phase};
use gpui::TestAppContext;

#[gpui::test]
fn a_wrapped_address_pressed_while_the_reader_works_still_opens(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let at = target(&view, cx, "wrapped");
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    {
        let _reader = inbox.lock().unwrap_or_else(|e| e.into_inner());
        press(cx, at, command());
        view.update(cx, |this, cx| {
            this.poll_link_resolve(cx);
            assert_eq!(this.terminal_status(), "Checking where the address ends…");
        });
    }
    settle_open(&view, cx, 5);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::WRAPPED));
}

#[gpui::test]
fn a_held_wrapped_address_waits_for_the_reader_too(cx: &mut TestAppContext) {
    let (view, cx, _wire) = touch::connected(cx);
    let at = target(&view, cx, "wrapped");
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    {
        let _reader = inbox.lock().unwrap_or_else(|e| e.into_inner());
        touch::hold(cx, at);
        view.update(cx, |this, cx| {
            this.poll_link_resolve(cx);
            this.poll_url_card(cx);
        });
    }
    touch::lift(cx, at);
    touch::settle_card(&view, cx);
    let card = touch::card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(card.phase(), Phase::Ready, "{:?}", card.proof);
    assert_eq!(card.ready_target(), Some(qa::WRAPPED));
    assert_eq!(cx.opened_url(), None);
}

/// The screen moved on before Herdr could be asked: the cell no longer
/// names what was pressed.
#[gpui::test]
fn a_press_not_yet_asked_is_dropped_when_the_screen_changes(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let at = target(&view, cx, "wrapped");
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    {
        let _reader = inbox.lock().unwrap_or_else(|e| e.into_inner());
        press(cx, at, command());
    }
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        surface.surface_revision += 1;
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
        this.poll_link_resolve(cx);
        assert_eq!(this.terminal_status(), Refusal::Changed.reason());
    });
    assert_eq!(cx.opened_url(), None);
}
