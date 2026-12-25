//! What used to need a tap: a composition that loses its place, a selection,
//! a paste, a new connection (SH1-156). A composition goes once to the place
//! it was made in, and the next key types.
use super::support::{Desk, terminal, terminal_on};
use crate::{app::Smoke, mock_peer, observation::Observation};
use gpui::{ClipboardItem, EntityInputHandler as _, TestAppContext};
use std::sync::mpsc;

fn w1(events: &[&str]) -> Vec<String> {
    events.iter().map(|e| format!("w1:p1:{e}")).collect()
}

/// The two ways a person starts a selection: the Select control, and a drag.
fn select(desk: &mut Desk<'_>, range: bool) {
    desk.update(|this, _, _| this.toggle_selection());
    if range {
        desk.click_terminal();
    }
    assert!(desk.update(|this, _, _| this.handoff.is_selecting()));
}

/// The ignored test of 153c583, in the form the input core makes possible.
#[gpui::test]
fn a_new_composition_after_a_lost_one_needs_no_tap(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("discard-me");
    desk.uikit_holds("discard-me"); // it ends the composition too
    desk.settings_and_back();
    desk.mark("new-composition");
    assert_eq!(
        desk.update(|this, _, _| this.composed().to_owned()),
        "new-composition"
    );
    desk.insert("new-commit");
    desk.press("y");
    assert_eq!(desk.received(), w1(&["discard-me", "new-commit", "y"]));
}

#[gpui::test]
fn a_key_does_not_let_a_late_commit_through_again(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("discard-me");
    desk.uikit_holds("discard-me");
    desk.settings_and_back();
    desk.press("ctrl-a");
    assert_eq!(desk.received(), w1(&["discard-me", "ctrl-a"]));
}

#[gpui::test]
fn letters_reach_the_terminal_after_a_tap_and_without_one(cx: &mut TestAppContext) {
    for tap in [false, true] {
        let mut desk = terminal(cx);
        desk.mark("てすと");
        desk.settings_and_back();
        if tap {
            desk.click_terminal();
            assert!(!desk.update(|this, _, _| this.handoff.select_mode));
        }
        desk.press("a");
        desk.press("ctrl-a");
        desk.press("b");
        assert_eq!(
            desk.received(),
            w1(&["てすと", "a", "ctrl-a", "b"]),
            "tap={tap}"
        );
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

#[gpui::test]
fn closing_settings_asks_for_the_keyboard_once(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let (records, recorded) = mpsc::sync_channel(256);
    desk.view.update(desk.cx, |this, _| {
        this.observation = Observation::injected(records);
    });
    desk.settings_and_back();
    let requests: Vec<_> = recorded
        .try_iter()
        .filter(|record| record["kind"] == "keyboard-request")
        .map(|record| record["reason"].clone())
        .collect();
    assert_eq!(requests, ["settings-close"]);
    desk.press("k");
    assert_eq!(desk.received(), w1(&["k"]));
}

/// Nothing typed or composed waits for the end of a selection, and nothing
/// overtakes a paste.
#[gpui::test]
fn a_selection_and_a_paste_keep_what_is_typed_in_order(cx: &mut TestAppContext) {
    for (paste, selected) in [(true, true), (false, true), (true, false)] {
        let mut desk = terminal(cx);
        desk.cx
            .write_to_clipboard(ClipboardItem::new_string("resume-paste".into()));
        desk.mark("おと");
        if selected {
            select(&mut desk, true);
            desk.insert("音"); // UIKit ends the composition on the tap
        }
        if paste {
            desk.update(|this, _, cx| this.start_paste(false, cx));
        }
        desk.insert("soft-text");
        assert!(!desk.update(|this, _, _| this.handoff.is_selecting()));
        desk.mark("かな");
        assert_eq!(desk.update(|this, _, _| this.composed().to_owned()), "かな");
        desk.insert("仮名");
        let mut expected = Vec::new();
        match (selected, paste) {
            (true, _) => expected.push("音"),
            // The paste ends the composition with the text it has.
            (false, true) => expected.push("おと"),
            (false, false) => {}
        }
        if paste {
            expected.push("[resume-paste]");
        }
        expected.extend(["soft-text", "仮名"]);
        desk.until("the paste", |this| this.input_port.pastes.running == 0);
        assert_eq!(
            desk.received(),
            w1(&expected),
            "paste={paste} selected={selected}"
        );
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

#[gpui::test]
fn a_fresh_key_ends_a_selection_and_a_repeat_or_copy_does_not(cx: &mut TestAppContext) {
    for report in [false, true] {
        for range in [false, true] {
            let mut desk = terminal(cx);
            desk.view.update(desk.cx, |this, _| {
                let mut inbox = this.terminal.link.inbox.lock();
                if let Ok(live) = &mut inbox {
                    live.keyboard_report_all = report;
                    live.dirty = true;
                }
            });
            desk.until("the keyboard mode", |this| {
                this.terminal.live.keyboard_report_all == report
            });
            select(&mut desk, range);
            // A repeat of an earlier press must neither end it nor leak.
            desk.held("ctrl-a");
            assert!(desk.update(|this, _, _| this.handoff.select_mode));
            if range {
                desk.press("cmd-c");
                assert_eq!(desk.update(|this, _, _| this.handoff.clipboard_writes), 1);
                assert!(desk.update(|this, _, _| this.handoff.select_mode));
            }
            desk.down("ctrl-a");
            desk.update(|this, _, _| {
                assert!(!this.handoff.select_mode, "a fresh key kept Select mode");
                assert!(this.handoff.selection.is_none(), "default clears it");
            });
            desk.up("ctrl-a");
            desk.press("left");
            let expected: &[_] = if report {
                &["ctrl-a", "ctrl-a^", "Left", "Left^"]
            } else {
                &["ctrl-a", "Left"]
            };
            assert_eq!(
                desk.received(),
                w1(expected),
                "range={range} report={report}"
            );
            desk.view
                .update(desk.cx, |this, _| this.terminal.link.pause());
        }
    }
}

#[gpui::test]
fn select_on_and_off_again_takes_no_letter(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.click_terminal();
    select(&mut desk, false);
    desk.press("c");
    select(&mut desk, false);
    desk.update(|this, _, _| {
        this.toggle_selection();
        assert!(!this.handoff.select_mode && this.handoff.selection.is_none());
    });
    desk.press("e");
    assert_eq!(desk.received(), w1(&["c", "e"]));
}

#[gpui::test]
fn a_kept_highlight_can_still_be_copied_while_typing(cx: &mut TestAppContext) {
    for keep in [false, true] {
        let mut desk = terminal(cx);
        desk.view
            .update(desk.cx, |this, _| this.handoff.keep_highlight_on_key = keep);
        select(&mut desk, true);
        desk.press("ctrl-a");
        desk.update(|this, _, _| {
            assert_eq!(this.handoff.selection.is_some(), keep);
            assert!(!this.handoff.is_selecting());
        });
        if keep {
            desk.press("cmd-c");
            assert_eq!(desk.update(|this, _, _| this.handoff.clipboard_writes), 1);
        }
        assert_eq!(desk.received(), w1(&["ctrl-a"]), "keep={keep}");
        desk.view
            .update(desk.cx, |this, _| this.terminal.link.pause());
    }
}

/// `unmarkText` keeps the text; a composition UIKit clears is gone.
#[gpui::test]
fn unmarking_commits_and_clearing_drops_the_composition(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("にほん");
    desk.unmark();
    desk.press("ctrl-a");
    desk.mark("だめ");
    desk.mark("");
    desk.press("b");
    assert_eq!(desk.received(), w1(&["にほん", "ctrl-a", "b"]));
}

/// The old connection is gone with its terminal: the person is told, and
/// nothing of it reaches the new one.
#[gpui::test]
fn a_reconnect_ends_a_selection_and_types_without_a_tap(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("discarded");
    select(&mut desk, true);
    desk.cx.update(|window, cx| window.blur(cx));
    let old = desk
        .view
        .update(desk.cx, |this, _| this.shown_terminal().dest);
    let client = desk.next_peer();
    desk.uikit_holds("discarded");
    desk.view.update(desk.cx, |this, cx| {
        this.terminal.test_client = Some(client);
        this.connect_terminal(cx);
    });
    desk.until("the new connection", |this| {
        this.terminal.test_client.is_none() && this.typing_is_live()
    });
    assert!(!desk.update(|this, _, _| this.handoff.select_mode));
    desk.update(|this, window, _| {
        assert!(this.input_port.focus.is_focused(window), "after a blur");
        let yebisu_input::Dest::Live(old) = old else {
            panic!("the old terminal was live");
        };
        let stale =
            sheprd_client::protocol::ClientPaneInputEvent::TextCommit("stale-generation".into());
        assert!(this.send_input(&old, stale).is_err());
    });
    desk.press("ctrl-a");
    assert_eq!(desk.received(), w1(&["ctrl-a"]));
}

#[gpui::test]
fn a_first_connection_takes_text_at_once(cx: &mut TestAppContext) {
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let mut desk = terminal_on(cx, client, wire);
    assert!(!desk.update(|this, _, _| this.typing_waits()));
    desk.insert("direct");
    desk.press("a");
    desk.press("ctrl-a");
    desk.press("left");
    assert_eq!(desk.received(), w1(&["direct", "a", "ctrl-a", "Left"]));
}

/// A composition in the Host field stays there when a terminal opens.
#[gpui::test]
fn a_composition_of_the_host_field_never_reaches_the_terminal(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let mut desk = Desk { view, cx, wire };
    desk.update(|this, _, cx| {
        this.setup.busy = false;
        this.hosts_open_add(crate::shell::add_host::SheetMode::Add, "", cx);
        this.setup.busy = false;
    });
    desk.mark("setup-mark");
    assert_eq!(
        desk.update(|this, _, _| this.host_text().to_owned()),
        "setup-mark"
    );
    desk.update(|this, window, cx| {
        this.hosts_close(cx);
        this.select_host("sandbox");
        this.terminal.open = true;
        // UIKit ends the composition of a field that is gone.
        this.replace_text_in_range(None, "setup-mark", window, cx);
    });
    assert_eq!(desk.notice(), None, "it had arrived");
    desk.install(client);
    desk.fit();
    desk.press("ctrl-a");
    assert_eq!(desk.received(), w1(&["ctrl-a"]));
}

#[gpui::test]
fn a_connection_without_a_writer_refuses_aloud_and_keeps_the_rest(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let handle = desk
        .view
        .update(desk.cx, |this, _| this.terminal.link.handle.take());
    desk.press("ctrl-a");
    assert!(desk.notice().is_some(), "nobody was told");
    desk.view
        .update(desk.cx, |this, _| this.terminal.link.handle = handle);
    desk.press("b");
    desk.press("ctrl-e");
    assert_eq!(desk.notice(), None);
    assert_eq!(
        desk.received(),
        w1(&["b", "ctrl-e"]),
        "a refused key replayed"
    );
}

/// Detach and Reconnect of a Herdr 2 host: what was being composed for the
/// old connection is refused aloud, and the new one types at once.
#[gpui::test]
fn a_herdr_2_host_attached_again_types_without_a_tap(cx: &mut TestAppContext) {
    let host = crate::core_mock::Host::default();
    let recorded = || host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    let (backend, _old) = recorded();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.update(|window, _| window.activate_window());
    // Herdr 2 has its own wire; this one stays silent.
    let (_, wire) = mpsc::channel();
    let mut desk = Desk { view, cx, wire };
    desk.update(|this, _, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    desk.until("the first connection", Smoke::typing_is_live);
    desk.mark("途中");
    desk.uikit_holds("途中");
    desk.update(|this, _, cx| {
        this.detach_core();
        this.sync_input(None, cx);
    });
    assert!(desk.notice().is_some(), "nobody was told");
    let (backend, wire) = recorded();
    desk.update(|this, _, cx| {
        this.terminal.core_test_backend = Some(backend);
        this.connect_terminal(cx);
    });
    desk.until("the second connection", Smoke::typing_is_live);
    desk.press("ctrl-a");
    desk.mark("あ");
    desk.insert("亜");
    desk.press("ctrl-e");
    let mut bytes = Vec::new();
    while !bytes.ends_with(&[5]) {
        let (_, part) = wire
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire at {bytes:?}: {e}"));
        bytes.extend(part);
    }
    assert_eq!(bytes, "\u{1}亜\u{5}".as_bytes());
    assert_eq!(desk.notice(), None);
}
