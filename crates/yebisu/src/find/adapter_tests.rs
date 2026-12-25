//! Production field + reader + Link + controlled receiving socket, not a model.
#![allow(clippy::unwrap_used)]
use super::regression_tests::{edit, install, key, on, open, settle, typed};
use crate::{app::Smoke, find::State, input_port::world::field, live::Live};
use gpui::{EntityInputHandler, TestAppContext};
use sheprd_client::{
    protocol::{ClientMessage, ClientPaneInputEvent},
    scrollback::TextPoint,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
#[gpui::test]
fn production_field_searches_utf8_paints_and_restores_one_fresh_terminal_commit(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect_search_only().unwrap();
    install(&view, cx, "p13-peer", client);
    open(&view, cx);
    for query in ["needle", "日本語"] {
        let deadline = Instant::now() + Duration::from_secs(10);
        edit(&view, cx, query);
        loop {
            if view.update(cx, |this, cx| {
                this.poll_find(cx);
                this.find.as_ref().is_some_and(|bar| {
                    bar.search.state == State::Matches && bar.search.query == query
                })
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "search response not applied");
            std::thread::sleep(Duration::from_millis(5));
        }
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            assert!(
                !this.find_highlights().is_empty(),
                "result did not reach production painter adapter"
            );
            assert_eq!(
                this.find
                    .as_ref()
                    .unwrap()
                    .search
                    .result
                    .as_ref()
                    .unwrap()
                    .total,
                2
            );
        });
        let before = view.update(cx, |this, _| {
            this.find
                .as_ref()
                .unwrap()
                .search
                .result
                .as_ref()
                .unwrap()
                .current
        });
        on(&view, cx, |this, window, cx| {
            this.input_key_down(&key("enter", false), window, cx);
        });
        loop {
            if view.update(cx, |this, cx| {
                this.poll_find(cx);
                let search = &this.find.as_ref().unwrap().search;
                search.state == State::Matches
                    && search.result.as_ref().is_some_and(|r| r.current != before)
            }) {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    // The last step result has passed through the connection reader and been
    // applied by poll_find. No other replies can follow it in this fixture.
    on(&view, cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(None, "変換中", Some(0..1), window, cx);
        assert!(typed(this).marked().is_some());
        // Escape goes to the input source, which gives the composition up.
        this.input_key_down(&key("escape", false), window, cx);
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        assert!(typed(this).marked().is_none());
        assert!(this.find.is_some(), "composing escape closed the search");
        // Whatever comes while the search is open is the field's.
        this.replace_text_in_range(None, "must-not-send", window, cx);
        assert!(typed(this).text().ends_with("must-not-send"));
        this.close_find(window, cx);
        assert!(this.terminal_has_keys());
    });
    settle(&view, cx);
    on(&view, cx, |this, window, cx| {
        this.replace_text_in_range(None, "fresh-only", window, cx);
    });
    settle(&view, cx);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut queries = Vec::new();
    let mut terminal = Vec::new();
    while let Ok(message) =
        receipts.recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: serde_json::Value = serde_json::from_str(&request).unwrap();
                if request["method"] == "pane.copy_search" {
                    queries.push(request["params"]["query"].as_str().unwrap().to_owned());
                }
            }
            ClientMessage::ClientShellPaneInput { events, .. } => terminal.extend(events),
            _ => {}
        }
        if terminal.len() == 1 {
            break;
        }
    }
    assert!(queries.iter().any(|q| q == "needle"));
    assert!(queries.iter().any(|q| q == "日本語"));
    assert_eq!(
        terminal,
        vec![ClientPaneInputEvent::TextCommit("fresh-only".into())]
    );
    assert!(
        !receipts
            .try_iter()
            .any(|m| matches!(m, ClientMessage::ClientShellPaneInput { .. }))
    );
    println!(
        "P13 search native adapter: exact ASCII/Japanese queries received; zero terminal bytes until close; one fresh post-close commit; physical IME unverified"
    );
}

/// Every way the terminal of a search goes away. The person asked for
/// another host: the search closes. Anything else leaves it open and says so,
/// and no answer that comes then is shown.
#[gpui::test]
fn a_colliding_reply_never_paints_on_another_terminal(cx: &mut TestAppContext) {
    use sheprd_client::{ClientEvent, protocol::ClientShellSnapshot};
    for fault in [
        "generation",
        "boot",
        "pane",
        "epoch",
        "mailbox",
        "host",
        "disconnect",
    ] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        view.update(cx, |this, _| {
            this.select_host("a");
            let mut live = Live::default();
            live.connected = true;
            live.methods = vec!["pane.copy_search".into()];
            let snapshot: ClientShellSnapshot =
                serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap();
            live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
            live.apply(ClientEvent::Surface(Arc::new(crate::find::peer::surface())));
            this.terminal.live = live.clone();
            *this.terminal.link.inbox.lock().unwrap() = live;
        });
        on(&view, cx, |this, window, cx| {
            this.open_find(window, cx);
            this.input_port.core.set_text(field::FIND, "needle");
            let bar = this.find.as_mut().unwrap();
            bar.search.set_query("needle");
            let params = bar.search.next(4, TextPoint::default()).unwrap();
            bar.search.sent("collision".into(), &params, Instant::now());
            let mut live = bar.inbox.lock().unwrap();
            live.search.ticket = Some((bar.search.scope.clone(), "collision".into()));
        });
        on(&view, cx, |this, window, cx| {
            let old = this.terminal.link.inbox.clone();
            {
                let mut live = old.lock().unwrap();
                match fault {
                    "generation" => this.terminal.link.generation += 1,
                    "boot" => {
                        let mut snapshot = live.snapshot.as_deref().unwrap().clone();
                        let mut surface = live.surface.as_deref().unwrap().clone();
                        snapshot.boot_id = "new-boot".into();
                        surface.boot_id = "new-boot".into();
                        live.snapshot = Some(Arc::new(snapshot));
                        live.surface = Some(Arc::new(surface));
                    }
                    "pane" => {
                        let mut snapshot = live.snapshot.as_deref().unwrap().clone();
                        snapshot.focused_pane_id = Some("other-pane".into());
                        live.snapshot = Some(Arc::new(snapshot));
                    }
                    "epoch" => live.input_epoch += 1,
                    "mailbox" | "host" => {}
                    "disconnect" => live.apply(ClientEvent::Disconnected {
                        reason: "after send".into(),
                        ssh: None,
                    }),
                    _ => unreachable!(),
                }
                // This is the reader's real response dispatch, before UI focus updates.
                live.apply(ClientEvent::Response {
                    request_id: "collision".into(),
                    response: serde_json::json!({"result": {
                        "type": "pane_copy_search", "pane_id": "w1:p1",
                        "content_revision": 4, "matches": [], "total": 0
                    }}),
                });
            }
            if matches!(fault, "mailbox" | "host") {
                // A new host can reuse the same boot/pane/generation and request ID.
                // The connection mailbox identity is still different.
                this.terminal.link.inbox = Arc::new(Mutex::new(this.terminal.live.clone()));
            }
            if fault == "host" {
                this.terminal.reconnect.target = "b".into();
            }
            this.poll_find(cx);
            assert!(this.find_highlights().is_empty(), "{fault}");
            if fault == "host" {
                assert!(this.find.is_none(), "the search followed the person");
                return;
            }
            let search = &this.find.as_ref().unwrap().search;
            assert!(search.result.is_none(), "{fault}");
            if fault == "epoch" {
                // Asked again, which this fixture has no connection for.
                assert_eq!(search.state, State::SendFailed);
                assert_eq!(search.query, "needle");
                return;
            }
            assert_eq!(search.state, State::Closed, "{fault}");
            // Typing goes on in the field, and the next Return closes it.
            this.replace_text_in_range(None, "s", window, cx);
            assert_eq!(typed(this).text(), "needles");
            this.input_key_down(&key("enter", false), window, cx);
            assert!(this.find.is_none(), "{fault}: Return did not close it");
        });
    }
}
