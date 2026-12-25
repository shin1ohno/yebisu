//! F04: Esc to an agent that has no focus, on both Herdrs.
use super::{core::report, *};
use crate::{
    core::escape::{Elsewhere, set_test_escaper},
    shell::{
        search::tests as peer,
        sidebar::tests::agent_menu::{H2_ROW, end_herdr2, focused, herdr2, wait_for},
    },
};
use serde_json::json;
use std::sync::{Mutex, PoisonError};

const OTHER: &str = "sidebar-agent-A-w2:p2";

fn escs(sent: &[String]) -> Vec<&str> {
    sent.iter()
        .filter(|event| event.contains("code: Esc"))
        .filter_map(|event| event.split(": ").next())
        .collect()
}

/// A left swipe on the agent of another space sends one Esc to its pane; no
/// focus moves and the open terminal gets nothing.
#[gpui::test]
fn a_swipe_left_sends_one_esc_to_the_unfocused_agent(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    tick(&view, cx);
    let before = view.read_with(cx, |this, _| (focused(this), this.board.selection));
    swipe(cx, OTHER, -200., 0.);
    let sent = peer::sent(&view, &receipts, cx);
    assert_eq!(escs(&sent), ["w2:p2"], "{sent:?}");
    assert_eq!(sent.len(), 1, "{sent:?}");
    view.read_with(cx, |this, _| {
        assert_eq!((focused(this), this.board.selection), before);
        assert!(this.terminal.navigating.is_none());
        let says = this
            .shell
            .inbox
            .escapes
            .says(&id("A", HerdrKind::Herdr1, "w2:p2"));
        assert_eq!(says, Some("Esc sent"));
    });
    // A second swipe right after it is the same wish.
    swipe(cx, OTHER, -200., 0.);
    assert!(peer::sent(&view, &receipts, cx).is_empty());
}

/// App Store review 1457604151: an ordinary gesture never types. A finger that
/// scrolls the list from a row and drifts left sends that agent nothing.
#[gpui::test]
fn review_1457604151_a_scroll_that_drifts_left_sends_no_esc(cx: &mut TestAppContext) {
    const ROW: &str = "sidebar-agent-A-w1:p1";
    let (view, receipts, cx) = peer::terminal(cx);
    // Low enough that the list has something to scroll.
    cx.simulate_resize(size(px(1200.), px(440.)));
    tick(&view, cx);
    let top =
        |cx: &mut VisualTestContext| cx.debug_bounds("sidebar-list").unwrap_or_default().top();
    let before = top(cx);
    // As long as a swipe that sends Esc, but more up and down than sideways.
    for (dy, moves) in [(-200., true), (200., false)] {
        swipe(cx, ROW, -60., dy);
        assert_eq!(top(cx) < before, moves, "the list scrolled by {dy}");
        view.read_with(cx, |this, _| {
            assert!(this.shell.inbox.swipes.open_row().is_none(), "{dy}");
        });
        let sent = peer::sent(&view, &receipts, cx);
        assert!(sent.is_empty(), "{sent:?}");
    }
}

/// The menu item does the same as the swipe.
#[gpui::test]
fn the_menus_send_esc_reaches_the_same_agent(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    tick(&view, cx);
    let at = cx.debug_bounds(OTHER).unwrap_or_default().center();
    touch(cx, TouchPhase::Started, at);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(501));
    cx.run_until_parked();
    touch(cx, TouchPhase::Ended, at);
    tap(cx, "sidebar-agent-esc");
    let sent = peer::sent(&view, &receipts, cx);
    assert_eq!(escs(&sent), ["w2:p2"], "{sent:?}");
}

/// Another host is on screen: its hidden neighbour still gets the Esc, and
/// only that one.
#[gpui::test]
fn an_agent_of_a_hidden_host_gets_its_esc(cx: &mut TestAppContext) {
    let (view, hidden, cx) = peer::terminal(cx);
    let shown = peer::connect(&view, cx, "B");
    tick(&view, cx);
    swipe(cx, OTHER, -200., 0.);
    assert_eq!(escs(&peer::sent(&view, &hidden, cx)), ["w2:p2"]);
    assert!(peer::sent(&view, &shown, cx).is_empty());
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, "B");
    });
}

/// A row of an older connection or daemon sends nothing.
#[gpui::test]
fn a_stale_row_sends_no_esc(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    tick(&view, cx);
    let now = view.read_with(cx, |this, _| this.terminal.link.generation);
    for (boot, generation, pane) in [
        ("boot-v1", now + 1, "w2:p2"),
        ("boot-v0", now, "w2:p2"),
        ("boot-v1", now, "w9:p9"),
    ] {
        view.update(cx, |this, cx| {
            let target = super::super::actions::AgentTarget {
                id: id("A", HerdrKind::Herdr1, pane),
                boot: boot.into(),
                generation,
                epoch: boot.into(),
            };
            let action = yebisu_parity::inbox::Action::SendEsc;
            assert!(this.run_agent_action(&target, action, cx).is_err());
        });
    }
    assert!(peer::sent(&view, &receipts, cx).is_empty());
}

/// While the reader holds the mailbox the Esc waits; it goes on the next
/// tick, once.
#[gpui::test]
fn a_busy_link_gets_the_esc_later_and_once(cx: &mut TestAppContext) {
    let (view, receipts, cx) = peer::terminal(cx);
    tick(&view, cx);
    let inbox = view.read_with(cx, |this, _| this.terminal.link.inbox.clone());
    let held = inbox.lock().unwrap_or_else(PoisonError::into_inner);
    swipe(cx, OTHER, -200., 0.);
    tick(&view, cx);
    drop(held);
    assert!(escs(&peer::sent(&view, &receipts, cx)).is_empty());
    tick(&view, cx);
    tick(&view, cx);
    assert_eq!(escs(&peer::sent(&view, &receipts, cx)), ["w2:p2"]);
}

fn received(receipts: &std::sync::mpsc::Receiver<(u32, Vec<u8>)>) -> Vec<(u32, Vec<u8>)> {
    let wait = std::time::Duration::from_millis(200);
    std::iter::from_fn(|| receipts.recv_timeout(wait).ok()).collect()
}

fn came_back(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &'static str, text: &str) {
    for _ in 0..200 {
        tick(view, cx);
        let id = id("pro-dev", HerdrKind::Herdr2, pane);
        let says = view.read_with(cx, |this, _| this.shell.inbox.escapes.says(&id));
        if says.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.read_with(cx, |this, _| {
        let id = id("pro-dev", HerdrKind::Herdr2, pane);
        assert_eq!(this.shell.inbox.escapes.says(&id), Some(text));
    });
}

/// Herdr 2, the agent's tab is not drawn: one Esc byte on a channel of its
/// own, and the drawn terminal and the focus stay.
#[gpui::test]
fn a_herdr2_agent_in_another_tab_gets_one_esc(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "inbox-esc-tab");
    tick(&view, cx);
    swipe(cx, H2_ROW, -200., 0.);
    let got = received(&receipts);
    let keys = got
        .iter()
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    assert_eq!(keys, [b"\x1b"], "{got:?}");
    view.read_with(cx, |this, _| {
        assert_eq!(focused(this).as_deref(), Some("t1"))
    });
    end_herdr2(&view, cx, &root);
}

/// Herdr 2, the agent is drawn beside the focused pane: its own channel gets
/// the Esc.
#[gpui::test]
fn a_herdr2_agent_in_the_drawn_tab_gets_one_esc(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "inbox-esc-drawn");
    let command = crate::core::Command::FocusAddress("t2".into());
    view.update(cx, |this, _| {
        this.try_core_command(command)
            .unwrap_or_else(|error| panic!("{error}"));
    });
    wait_for(&view, cx, "t2 drawn", |this| {
        focused(this).as_deref() == Some("t2")
    });
    received(&receipts);
    report(
        &view,
        cx,
        json!({"app": "claude", "state": "working", "title": "agent t2"}),
    );
    swipe(cx, H2_ROW, -200., 0.);
    let got = received(&receipts);
    let keys = got
        .iter()
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    assert_eq!(keys, [b"\x1b"], "{got:?}");
    // The drawn pane's own channel: a second Esc comes the same way, where a
    // terminal attached for one Esc has a new channel each time.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    tick(&view, cx);
    swipe(cx, H2_ROW, -200., 0.);
    assert_eq!(received(&receipts), got);
    end_herdr2(&view, cx, &root);
}

/// Herdr 2, the agent runs in a session yebisu is not connected to: the
/// request names that session, the core it was seen on and the address; a
/// refusal is shown on the row.
#[gpui::test]
fn a_herdr2_agent_in_another_session_is_reached_through_its_core(cx: &mut TestAppContext) {
    static ASKED: Mutex<Vec<Elsewhere>> = Mutex::new(Vec::new());
    let (view, receipts, root, cx) = herdr2(cx, "inbox-esc-session");
    let _escaper = set_test_escaper(
        "pro-dev",
        Arc::new(|target| {
            let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
            asked.push(target.clone());
            if asked.len() == 1 {
                Ok(())
            } else {
                Err(crate::Error::Ssh("Herdr 2 session changed".into()))
            }
        }),
    );
    let status = json!({"app": "claude", "state": "working", "title": "far"});
    let line = json!(["space-7", ["core-7", [
        {"address": "t9", "state": "live", "status": status, "labels": {"herdr.pinned": "1"}},
    ], 70]]);
    view.update(cx, |this, cx| {
        let core = this
            .terminal
            .core
            .as_ref()
            .unwrap_or_else(|| panic!("core"));
        core.publish_discovery(None, "pro-dev", format!("{line}\n").as_bytes())
            .unwrap_or_else(|error| panic!("{error}"));
        this.note_inbox_update();
        this.poll_inbox(cx);
        cx.notify();
    });
    cx.run_until_parked();
    let row = r"sidebar-core-agent-pro-dev-space-7\u{0}t9";
    let pane = "space-7\0t9";
    swipe(cx, row, -200., 0.);
    came_back(&view, cx, pane, "Esc sent");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    tick(&view, cx);
    swipe(cx, row, -200., 0.);
    came_back(&view, cx, pane, "Esc not sent");
    let wanted = Elsewhere {
        session: "space-7".into(),
        core_id: "core-7".into(),
        address: "t9".into(),
    };
    let asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*asked, [wanted.clone(), wanted]);
    assert!(received(&receipts).is_empty(), "nothing on this session");
    end_herdr2(&view, cx, &root);
}

/// The link checks for itself: the row's own check may be a tick old.
#[gpui::test]
fn the_link_refuses_another_connection_daemon_or_pane(cx: &mut TestAppContext) {
    use crate::link::escape::Escape;
    let (view, receipts, cx) = peer::terminal(cx);
    view.update(cx, |this, _| {
        let link = &this.terminal.link;
        let now = link.generation;
        assert!(link.send_escape("boot-v1", now + 1, "w2:p2").is_err());
        assert!(link.send_escape("boot-v0", now, "w2:p2").is_err());
        assert!(link.send_escape("boot-v1", now, "w9:p9").is_err());
    });
    assert!(peer::sent(&view, &receipts, cx).is_empty());
    view.update(cx, |this, _| {
        let link = &this.terminal.link;
        let sent = link.send_escape("boot-v1", link.generation, "w2:p2");
        assert_eq!(sent.ok(), Some(Escape::Sent));
    });
    assert_eq!(escs(&peer::sent(&view, &receipts, cx)), ["w2:p2"]);
}
