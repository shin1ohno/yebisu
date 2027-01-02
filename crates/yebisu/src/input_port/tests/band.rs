//! The key band and the keyboard's bar. A tap on one of their keys can come
//! right after something changed, before a frame told the core of it: the key
//! goes where the cursor is by then.
use super::support::{Desk, popup, terminal, texts};
use crate::{app::Smoke, live::Live, shell::key_band::Action};
use gpui::{Context, TestAppContext, Window};
use std::sync::{Arc, PoisonError};

/// A terminal under a software keyboard, which has the keys.
fn banded(cx: &mut TestAppContext) -> Desk<'_> {
    let mut desk = terminal(cx);
    crate::shell::key_band::tests::float_keyboard(&desk.view, desk.cx);
    desk.fit();
    desk
}

/// What a person taps: a key that is sent as a key, one that is text, and one
/// that is latched for the letter behind it.
const KEYS: [Action; 3] = [Action::Key("tab"), Action::Text("|"), Action::Control];

/// Something changes, and a key of the band is tapped before the next frame;
/// then the software keyboard types `letter`. Once for each of `KEYS`.
fn tap_after(
    desk: &mut Desk<'_>,
    letter: &str,
    change: impl Fn(&mut Smoke, &mut Window, &mut Context<Smoke>),
    back: impl Fn(&mut Smoke, &mut Window, &mut Context<Smoke>),
) {
    for key in KEYS {
        desk.update(|this, window, cx| {
            change(this, window, cx);
            this.press_key_band(key, window, cx);
        });
        desk.insert(letter);
        desk.update(|this, window, cx| {
            back(this, window, cx);
            this.sync_input(Some(window), cx);
        });
    }
}

/// What `tap_after` gives the terminal `to`.
fn arrived(to: &str, letter: &str) -> Vec<String> {
    let events = ["Tab", letter, "|", letter, &format!("ctrl-{letter}")];
    events.map(|event| format!("{to}:{event}")).to_vec()
}

/// The same change to what is shown and to what the reader has, which the core
/// does not hear of (`Desk::both` tells it).
fn change(this: &mut Smoke, change: impl Fn(&mut Live)) {
    change(&mut this.terminal.live);
    let inbox = this.terminal.link.inbox.clone();
    change(&mut inbox.lock().unwrap_or_else(PoisonError::into_inner));
}

fn focus(live: &mut Live, pane: &str) {
    if let Some(snapshot) = live.snapshot.as_mut() {
        Arc::make_mut(snapshot).focused_pane_id = Some(pane.into());
    }
}

/// A popup opens or closes over the pane, and another pane gets the focus.
#[gpui::test]
fn a_band_key_goes_to_the_terminal_that_is_shown_now(cx: &mut TestAppContext) {
    let mut desk = banded(cx);
    let opens = |this: &mut Smoke, _: &mut Window, _: &mut Context<Smoke>| {
        change(this, |live| popup(live, Some("popup-1")));
    };
    let closes = |this: &mut Smoke, _: &mut Window, _: &mut Context<Smoke>| {
        change(this, |live| popup(live, None));
    };
    tap_after(&mut desk, "a", opens, closes);
    assert_eq!(desk.received(), arrived("popup-1", "a"));
    desk.both(|live| popup(live, Some("popup-1")));
    tap_after(&mut desk, "b", closes, opens);
    assert_eq!(desk.received(), arrived("w1:p1", "b"));
    desk.both(|live| popup(live, None));
    tap_after(
        &mut desk,
        "c",
        |this, _, _| change(this, |live| focus(live, "w1:p3")),
        |this, _, _| change(this, |live| focus(live, "w1:p1")),
    );
    assert_eq!(desk.received(), arrived("w1:p3", "c"));
}

/// The person goes to another host: the one that was left gets nothing more,
/// also if only a key of the band is tapped.
#[gpui::test]
fn a_band_key_goes_to_the_connection_that_is_there_now(cx: &mut TestAppContext) {
    for key in KEYS {
        let mut desk = banded(cx);
        desk.update(|this, window, cx| {
            this.select_host("other-host");
            this.press_key_band(key, window, cx);
        });
        desk.insert("a"); // for the host that is on its way
        assert_eq!(desk.notice(), None);
        let (client, left) = desk.next_peer_keeping_the_old();
        desk.install(client);
        desk.until("the other host", Smoke::typing_is_live);
        let expected: &[_] = match key {
            Action::Key(_) => &["w1:p1:Tab", "w1:p1:a"],
            Action::Text(_) => &["w1:p1:|", "w1:p1:a"],
            _ => &["w1:p1:ctrl-a"],
        };
        assert_eq!(desk.received(), expected, "{key:?}");
        assert_eq!(texts(&left), [""; 0], "{key:?}: the host that was left");

        // The links are put away, as in the background: nobody takes a key.
        desk.update(|this, window, cx| {
            this.terminal.reconnect.suspended = true;
            this.press_key_band(key, window, cx);
            assert!(this.input_port.core.latch().is_empty());
        });
        let latches = matches!(key, Action::Control);
        assert_eq!(desk.notice().is_some(), !latches, "{key:?}: who was told");
        assert_eq!(desk.received(), [""; 0], "{key:?}");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// A sheet opens or closes. Under it the terminal gets nothing, and with it
/// gone the terminal has the keys at once.
#[gpui::test]
fn a_band_key_goes_to_the_sheet_or_what_is_under_it_now(cx: &mut TestAppContext) {
    let mut desk = banded(cx);
    for key in KEYS {
        desk.update(|this, window, cx| {
            this.open_hosts(cx);
            this.press_key_band(key, window, cx);
            assert!(this.input_port.core.latch().is_empty(), "for a sheet");
            this.hosts_close(cx);
            this.sync_input(Some(window), cx);
        });
    }
    assert_eq!(desk.received(), [""; 0], "it went through the sheet");
    desk.update(|this, _, cx| this.open_hosts(cx));
    tap_after(
        &mut desk,
        "a",
        |this, _, cx| this.hosts_close(cx),
        |this, _, cx| {
            this.open_hosts(cx);
        },
    );
    assert_eq!(desk.received(), arrived("w1:p1", "a"));
}
