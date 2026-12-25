//! A message on its way: one paste, Return, then the keys typed meanwhile,
//! and a draft that every failure keeps.
use super::*;

#[gpui::test]
fn keys_typed_after_send_follow_the_return(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        open(&view, cx);
        type_text(&view, cx, "first");
        press_return(&view, cx, true);
        send(&view, cx);
        cx.simulate_input("n");
        cx.simulate_input("e");
        assert_eq!(
            peer.wait(&view, cx, 4),
            ["paste:first", "key:enter", "text:n", "text:e"],
            "core {core}"
        );
    }
}

#[gpui::test]
fn issue_2090_a_japanese_message_is_never_typed_a_second_time(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        open(&view, cx);
        type_text(&view, cx, "直して");
        mark(&view, cx, "にほん");
        press_return(&view, cx, true);
        tap(cx, "compose-send");
        // UIKit commits the composition late, to the terminal's text client,
        // even after another key: that key does not prove that it is over.
        cx.simulate_keystrokes("shift-a");
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.replace_text_in_range(None, "日本", window, cx)
            })
        });
        assert_eq!(
            peer.wait(&view, cx, 2),
            ["paste:直してにほん", "key:enter"],
            "core {core}"
        );
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.replace_text_in_range(None, "日本", window, cx)
            })
        });
        assert_eq!(peer.received(&view, cx), [""; 0], "core {core}");
        // The next tap or the retired text client gives typing back.
        view.update(cx, |this, _| this.terminal.input.fresh_gesture());
        cx.simulate_input("x");
        assert_eq!(peer.wait(&view, cx, 1), ["text:x"], "core {core}");
    }
}

#[gpui::test]
fn no_text_can_end_the_paste_that_holds_it(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, true);
    open(&view, cx);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "ls\u{1b}[201~\r\nrm -rf x\u{9b}201~\n\n".into(),
    ));
    tap(cx, "compose-paste");
    press_return(&view, cx, false);
    tap(cx, "compose-send");
    assert_eq!(peer.wait(&view, cx, 1), ["paste:ls[201~\nrm -rf x201~"]);
}

#[gpui::test]
fn a_message_for_another_pane_stays_a_draft_with_the_reason(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        open(&view, cx);
        type_text(&view, cx, "keep me");
        // The pane that the sheet was opened for is gone.
        view.update(cx, |this, _| {
            if let Some(open) = &mut this.shell.compose.open {
                open.target.boot = "another boot".into();
            }
        });
        send(&view, cx);
        settle(&view, cx);
        assert_eq!(peer.received(&view, cx), [""; 0], "core {core}");
        view.read_with(cx, |this, _| {
            assert_eq!(this.shell.compose.desk.drafts().len(), 1);
            assert!(this.terminal.live.status.starts_with("Not sent"));
            assert!(!this.handoff.preparing);
        });
        open(&view, cx);
        assert_eq!(text(&view, cx), "keep me");
        assert!(cx.debug_bounds("compose-notice").is_some());
        // Now it goes, and once.
        press_return(&view, cx, false);
        send(&view, cx);
        assert_eq!(peer.wait(&view, cx, 1), ["paste:keep me"], "core {core}");
        settle(&view, cx);
        assert!(!view.read_with(cx, |this, _| this.compose_has_draft()));
    }
}

#[gpui::test]
fn a_lost_connection_keeps_the_draft(cx: &mut TestAppContext) {
    let probe = crate::core_mock::paste::Probe::default();
    let (view, cx, peer) = connected_to(cx, true, probe.clone());
    open(&view, cx);
    type_text(&view, cx, "keep me");
    probe
        .close
        .store(true, std::sync::atomic::Ordering::Release);
    until(&view, cx, |this| !this.terminal.live.connected);
    send(&view, cx);
    settle(&view, cx);
    assert_eq!(peer.received(&view, cx), [""; 0]);
    view.read_with(cx, |this, _| {
        assert_eq!(this.shell.compose.desk.drafts().len(), 1);
    });
}

#[gpui::test]
fn an_empty_message_is_refused_in_the_sheet(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, " \n");
    tap(cx, "compose-send");
    assert!(view.read_with(cx, |this, _| this.compose_open()));
    assert!(cx.debug_bounds("compose-notice").is_some());
    assert_eq!(peer.received(&view, cx), [""; 0]);
}

/// Puts an agent into the pane in front, as the host's next snapshot would.
fn agent(view: &Entity<Smoke>, cx: &mut gpui::VisualTestContext, app: &str, status: AgentStatus) {
    view.update(cx, |this, _| {
        let snapshot = this
            .terminal
            .live
            .snapshot
            .as_mut()
            .map(std::sync::Arc::make_mut)
            .unwrap_or_else(|| panic!("no snapshot"));
        let pane = snapshot.focused_pane_id.clone().unwrap_or_default();
        let agent = serde_json::from_value(serde_json::json!({
            "pane_id": pane, "workspace_id": "w1", "tab_id": "t1", "name": null,
            "display_agent": null, "agent": app, "title": null, "terminal_title": null,
            "terminal_title_stripped": null, "agent_status": "idle", "state_change_seq": 1,
            "state_labels": [], "tokens": [], "focused": true,
        }));
        let mut agent: sheprd_client::protocol::ClientShellAgent =
            agent.unwrap_or_else(|error| panic!("{error}"));
        agent.agent_status = status;
        snapshot.agents = vec![agent];
    });
}

#[gpui::test]
fn issue_491_codex_gets_the_right_key_before_return(cx: &mut TestAppContext) {
    for (app, received) in [
        ("codex", &["paste:a\nb", "key:right", "key:enter"][..]),
        ("claude", &["paste:a\nb", "key:enter"][..]),
    ] {
        let (view, cx, peer) = connected(cx, false);
        agent(&view, cx, app, AgentStatus::Idle);
        open(&view, cx);
        type_text(&view, cx, "a\nb");
        agent(&view, cx, app, AgentStatus::Idle);
        send(&view, cx);
        assert_eq!(peer.wait(&view, cx, received.len()), received, "{app}");
    }
}

/// A custom key of the key bar with Return has the same reader.
#[gpui::test]
fn issue_491_a_snippets_return_reaches_codex_as_a_key(cx: &mut TestAppContext) {
    use yebisu_parity::key_rows::{Draft, Edit, KeyRows, Sends};
    let (view, cx, peer) = connected(cx, false);
    let mut rows = KeyRows::default();
    let ids = ["go on", "a\nb"].map(|text| {
        let draft = Draft {
            label: "key".into(),
            name: String::new(),
            sends: Sends::Text {
                text: text.into(),
                enter: true,
            },
        };
        let added = rows.apply(Edit::AddCustom(draft));
        added.ok().and_then(|added| added.added()).unwrap_or(0)
    });
    view.update(cx, |this, _| this.shell.frame.key_rows = rows.into());
    for (app, id, received) in [
        (
            "codex",
            ids[0],
            &["text:go on", "key:right", "key:enter"][..],
        ),
        (
            "codex",
            ids[1],
            &["paste:a\nb", "key:right", "key:enter"][..],
        ),
        ("claude", ids[0], &["text:go on", "key:enter"][..]),
    ] {
        agent(&view, cx, app, AgentStatus::Idle);
        view.update_in(cx, |this, window, cx| this.press_bar_key(id, window, cx));
        assert_eq!(peer.wait(&view, cx, received.len()), received, "{app}");
    }
}

#[gpui::test]
fn issue_1017_a_blocked_agent_gets_its_answer_as_a_key(cx: &mut TestAppContext) {
    for (status, received) in [
        (AgentStatus::Blocked, &["text:2"][..]),
        (AgentStatus::Idle, &["paste:2", "key:enter"][..]),
    ] {
        let (view, cx, peer) = connected(cx, false);
        agent(&view, cx, "claude", status);
        open(&view, cx);
        type_text(&view, cx, "2");
        agent(&view, cx, "claude", status);
        send(&view, cx);
        assert_eq!(peer.wait(&view, cx, received.len()), received, "{status:?}");
        settle(&view, cx);
        assert!(!view.read_with(cx, |this, _| this.compose_has_draft()));
    }
}

/// Herdr 2 says why an agent is blocked; only a question takes one key.
#[gpui::test]
fn issue_1017_herdr_2_types_an_answer_to_a_question_only(cx: &mut TestAppContext) {
    for (state, kind, received) in [
        ("blocked", Some("question"), &["text:2"][..]),
        ("blocked", Some("permission"), &["text:2"][..]),
        ("blocked", Some("auth"), &["paste:2", "key:enter"][..]),
        ("idle", None, &["paste:2", "key:enter"][..]),
    ] {
        let (view, cx, peer) = connected(cx, true);
        view.update(cx, |this, _| {
            let snapshot = this.terminal.live.snapshot.as_ref();
            let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
            let status = serde_json::from_value(serde_json::json!({
                "app": "claude-code", "state": state, "kind": kind,
            }));
            let status = crate::shell::herdr2_frame::CoreStatus {
                address: pane.unwrap_or_default(),
                status: Some(status.unwrap_or_else(|error| panic!("{error}"))),
            };
            if let Some(core) = &this.terminal.core {
                core.statuses_mailbox().publish(vec![status]);
            }
        });
        open(&view, cx);
        type_text(&view, cx, "2");
        send(&view, cx);
        assert_eq!(
            peer.wait(&view, cx, received.len()),
            received,
            "{state} {kind:?}"
        );
    }
}

#[gpui::test]
fn a_message_waits_behind_a_paste_that_is_under_way(cx: &mut TestAppContext) {
    let probe = crate::core_mock::paste::Probe {
        bracketed: true,
        ..Default::default()
    };
    probe.lock().replies.push_back(None);
    let (view, cx, peer) = connected_to(cx, true, probe.clone());
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(4, 4)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap_or_else(|error| panic!("{error}"));
    let size = png.get_ref().len();
    crate::handoff_clipboard::INJECTED
        .with(|slot| *slot.borrow_mut() = Some(Ok(Payload::Image(png.into_inner()))));
    view.update(cx, |this, cx| this.start_paste(true, cx));
    until(&view, cx, |_| probe.lock().puts.len() == 1);
    open(&view, cx);
    // Opening a sheet cancels a paste that has not left (docs/p8-contract.md).
    type_text(&view, cx, "after");
    press_return(&view, cx, false);
    send(&view, cx);
    for _ in 0..4 {
        tick(&view, cx);
    }
    probe
        .lock()
        .releases
        .push((0, serde_json::json!({"path": "/late.png", "bytes": size})));
    assert_eq!(peer.wait(&view, cx, 1), ["paste:after"]);
}
