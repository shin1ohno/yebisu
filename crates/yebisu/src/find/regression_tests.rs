//! D1-D5 regressions exercise production callbacks and actual receiving sockets.
#![allow(clippy::unwrap_used)]
use super::available;
use crate::{app::Smoke, edit_menu::EditAction, find::State, input_port::world::field};
use gpui::{
    ClipboardItem, Entity, EntityInputHandler, KeyDownEvent, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext,
};
use sheprd_client::{
    Client,
    protocol::{ClientKeyKind, ClientMessage, ClientPaneInputEvent},
};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
pub(super) fn key(name: &'static str, held: bool) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke::parse(name).unwrap_or_else(|e| panic!("key: {e}")),
        is_held: held,
        prefer_character_input: false,
    }
}
pub(super) fn install(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    host: &str,
    client: Client,
) {
    view.update(cx, |this, _| {
        this.select_host(host);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            // The poll after the first frame says that the host is shown.
            available(&this.terminal) && this.terminal.switch.asked().is_none()
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "P13 peer startup");
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// Runs `f` as a callback of the window does.
pub(super) fn on<R>(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
) -> R {
    cx.update(|window, cx| view.update(cx, |this, cx| f(this, window, cx)))
}
pub(super) fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    on(view, cx, |this, window, cx| {
        this.open_find(window, cx);
        assert!(this.find.is_some(), "search did not open");
        assert!(this.field_has_cursor(field::FIND));
    });
    // Text that UIKit sends in the turn of a change is for the place before.
    cx.run_until_parked();
}
/// The field as the input core has it.
pub(super) fn typed(this: &Smoke) -> yebisu_input::Document {
    let typed = this.input_port.core.field(field::FIND);
    typed.unwrap_or_else(|| panic!("no search field")).clone()
}
pub(super) fn select_all(this: &mut Smoke) {
    let end = typed(this).len();
    this.input_port.core.select(0..end);
}
pub(super) fn edit(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    on(view, cx, |this, window, cx| {
        select_all(this);
        this.replace_text_in_range(None, text, window, cx);
    });
    cx.run_until_parked();
}
/// "pre:変😀中:post", the middle marked and the emoji selected.
pub(super) fn compose_in_the_middle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.set_field_text(field::FIND, "pre::post", cx);
        cx.notify();
    });
    cx.run_until_parked(); // UIKit is told of the new text
    on(view, cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(Some(4..4), "変😀中", Some(1..3), window, cx);
        assert_eq!(typed(this).text(), "pre:変😀中:post");
        assert_eq!(typed(this).marked(), Some(4..8));
        assert_eq!(typed(this).selected(), 5..7);
    });
}
fn matched(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.poll_find(cx);
            this.find
                .as_ref()
                .is_some_and(|b| b.search.state == State::Matches)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "P13 actual socket result");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn terminal(receipts: &Receiver<ClientMessage>) -> Vec<ClientPaneInputEvent> {
    receipts
        .try_iter()
        .flat_map(|m| match m {
            ClientMessage::ClientShellPaneInput { events, .. } => events,
            _ => Vec::new(),
        })
        .collect()
}
/// The main queue runs, so the core hands on what it kept behind UIKit's
/// late text. This peer keeps its size: the one asked for is forgotten.
pub(super) fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    for _ in 0..4 {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.sync_input(None, cx);
        });
        cx.run_until_parked();
    }
}
pub(super) fn barrier(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    receipts: &Receiver<ClientMessage>,
    label: &str,
) -> Vec<ClientPaneInputEvent> {
    // Reserve a one-way payload for this barrier. The app can send Focus(false)
    // on deactivation or when reclaiming geometry before it sends the input.
    let marker = [ClientPaneInputEvent::Paste(format!(
        "p13-test-barrier:{label}"
    ))];
    settle(view, cx);
    view.update(cx, |this, _| {
        this.terminal
            .link
            .handle
            .as_ref()
            .unwrap()
            .send_input("boot-v1", "w1:p1", marker.clone())
            .unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut events = Vec::new();
    loop {
        match receipts
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|error| panic!("P13 input barrier {label}: {error}"))
        {
            ClientMessage::ClientShellPaneInput {
                pane_id,
                events: next,
            } => {
                assert_eq!(pane_id, "w1:p1");
                if next == marker {
                    return events;
                }
                events.extend(next);
            }
            ClientMessage::ClientShellPopupInput { .. } => {
                panic!("P13 input barrier {label}: input reached a popup");
            }
            _ => {}
        }
    }
}

#[gpui::test]
fn d5_text_after_the_close_needs_no_key_and_no_tap(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect_search_only().unwrap();
    install(&view, cx, "d5", client);
    open(&view, cx);
    edit(&view, cx, "same😀");
    assert!(
        barrier(&view, cx, &receipts, "open").is_empty(),
        "D5 the query reached the terminal"
    );
    on(&view, cx, |this, window, cx| this.close_find(window, cx));
    settle(&view, cx);
    on(&view, cx, |this, window, cx| {
        this.replace_text_in_range(None, "same😀", window, cx);
    });
    settle(&view, cx);
    on(&view, cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(None, "same😀", Some(1..3), window, cx);
        assert!(this.composing_at_terminal(), "D5 fresh mark rejected");
        this.replace_text_in_range(None, "same😀", window, cx);
    });
    // A composition also brings a scrolled terminal back to its end.
    let mut typed = barrier(&view, cx, &receipts, "after-close");
    typed.retain(|event| !matches!(event, ClientPaneInputEvent::Mouse { .. }));
    assert_eq!(
        typed,
        vec![
            ClientPaneInputEvent::TextCommit("same😀".into()),
            ClientPaneInputEvent::TextCommit("same😀".into())
        ],
        "D5 fresh callbacks did not reach the terminal exactly once"
    );
}

/// A reader that holds the mailbox while search closes keeps nothing from
/// the terminal: what is typed then arrives once.
#[gpui::test]
fn f1_a_busy_mailbox_at_close_keeps_no_input(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect_quiet(false).unwrap();
    install(&view, cx, "f1", client);
    open(&view, cx);
    on(&view, cx, |this, window, cx| {
        let inbox = this.terminal.link.inbox.clone();
        let busy = inbox.lock().unwrap();
        this.close_find(window, cx);
        assert!(this.find.is_none() && this.terminal_has_keys());
        this.terminal.size = None;
        this.replace_text_in_range(None, "fresh", window, cx);
        drop(busy);
    });
    assert_eq!(
        barrier(&view, cx, &receipts, "f1-after"),
        vec![ClientPaneInputEvent::TextCommit("fresh".into())],
        "F1 terminal input did not return to the current target exactly once"
    );
}

#[gpui::test]
fn d2_close_escape_owns_repeat_and_release_in_both_report_modes(cx: &mut TestAppContext) {
    for report_all in [false, true] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        let (client, receipts) = crate::find::peer::connect_quiet(report_all).unwrap();
        install(&view, cx, "d2", client);
        open(&view, cx);
        let up = KeyUpEvent {
            keystroke: key("escape", false).keystroke,
        };
        on(&view, cx, |this, window, cx| {
            this.input_key_down(&key("escape", false), window, cx);
            assert!(this.find.is_none(), "D2 Escape did not close search");
            this.terminal.size = None;
        });
        for _ in 0..2 {
            on(&view, cx, |this, window, cx| {
                this.input_key_down(&key("escape", true), window, cx);
            });
            crate::input_port::tests::support::repeat_counts(cx);
        }
        on(&view, cx, |this, window, cx| {
            this.input_key_up(&up, window, cx)
        });
        assert!(
            barrier(&view, cx, &receipts, "d2-closing").is_empty(),
            "D2 the closing Escape reached the terminal"
        );
        on(&view, cx, |this, window, cx| {
            this.terminal.size = None;
            this.input_key_down(&key("escape", false), window, cx);
            this.input_key_up(&up, window, cx);
        });
        let events = barrier(&view, cx, &receipts, "d2-fresh");
        let kinds: Vec<_> = events
            .iter()
            .map(|event| match event {
                ClientPaneInputEvent::Key { kind, .. } => *kind,
                other => panic!("D2 {other:?}"),
            })
            .collect();
        let expected: &[ClientKeyKind] = if report_all {
            &[ClientKeyKind::Press, ClientKeyKind::Release]
        } else {
            &[ClientKeyKind::Press]
        };
        assert_eq!(
            kinds, expected,
            "D2 fresh press did not reach the pane once"
        );
    }
}

#[gpui::test]
fn d3_partial_mark_delete_replace_then_escape_keeps_search_open(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect().unwrap();
    install(&view, cx, "d3", client);
    open(&view, cx);
    compose_in_the_middle(&view, cx);
    on(&view, cx, |this, window, cx| {
        this.replace_text_in_range(Some(5..7), "", window, cx);
        assert_eq!(typed(this).text(), "pre:変中:post");
        assert_eq!(
            typed(this).marked(),
            Some(4..6),
            "D3 native partial deletion committed remaining mark"
        );
        this.replace_text_in_range(Some(5..6), "😀", window, cx);
        assert_eq!(
            typed(this).marked(),
            Some(4..7),
            "D3 UTF16 replacement lost marked span"
        );
        // The input source gives the composition up on Escape.
        this.input_key_down(&key("escape", false), window, cx);
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        assert!(typed(this).marked().is_none());
        assert_eq!(typed(this).text(), "pre::post");
        assert!(
            this.find.is_some(),
            "D3 Escape after partial edit closed search"
        );
    });
    assert!(terminal(&receipts).is_empty());
}

/// UIKit sends the Command-X press here first, gets it back as its input
/// source composes, and then asks for the cut: only what is selected goes.
#[gpui::test]
fn d4_a_cut_keeps_the_rest_of_the_composition(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect().unwrap();
    install(&view, cx, "d4", client);
    open(&view, cx);
    compose_in_the_middle(&view, cx);
    on(&view, cx, |this, window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        this.input_key_down(&key("cmd-x", false), window, cx);
        assert!(this.edit_composition(EditAction::Cut, window, cx));
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("😀"),
            "D4 Cut copied outside the explicit UTF16 selection"
        );
        assert_eq!(
            typed(this).text(),
            "pre:変中:post",
            "D4 Cut deleted unselected marked text"
        );
        assert_eq!(
            typed(this).marked(),
            Some(4..6),
            "D4 Cut committed remaining mark"
        );
        assert_eq!(typed(this).selected(), 5..5);
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        assert_eq!(typed(this).text(), "pre::post");
        assert!(this.find.is_some(), "D4 the cut closed search");
    });
    // A later round-trip on the same FIFO socket is a receiving-side barrier.
    edit(&view, cx, "needle");
    matched(&view, cx);
    assert!(
        terminal(&receipts).is_empty(),
        "D4 Cut/Escape leaked terminal bytes"
    );
}

#[gpui::test]
fn d4_ime_commit_none_still_replaces_whole_marked_clause(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect().unwrap();
    install(&view, cx, "d4-commit", client);
    open(&view, cx);
    compose_in_the_middle(&view, cx);
    on(&view, cx, |this, window, cx| {
        this.replace_text_in_range(None, "確定", window, cx);
        assert_eq!(
            typed(this).text(),
            "pre:確定:post",
            "D4 IME None contract changed"
        );
        assert!(typed(this).marked().is_none());
        assert_eq!(typed(this).selected(), 6..6);
    });
    edit(&view, cx, "needle");
    matched(&view, cx);
    assert!(terminal(&receipts).is_empty());
}
#[gpui::test]
fn offscreen_match_receives_scroll_and_paints_the_new_viewport(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect().unwrap();
    install(&view, cx, "scroll", client);
    open(&view, cx);
    edit(&view, cx, "beyond");
    matched(&view, cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            !this.find_highlights().is_empty()
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "offscreen result was never scrolled into painter viewport"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // The peer resizes its pane to each received window size, so the expected
    // centring offset comes from the rows it last received, not its first frame.
    let mut rows = u64::from(crate::find::peer::surface().frame.height);
    let mut scrolled = None;
    while let Ok(message) = receipts.try_recv() {
        match message {
            ClientMessage::ClientShellResize { surface_size, .. } => {
                rows = u64::from(surface_size.rows);
            }
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: serde_json::Value = serde_json::from_str(&request).unwrap();
                if request["method"] == "pane.scroll" {
                    assert_eq!(request["params"]["offset_from_bottom"], rows / 2);
                    scrolled = Some(rows / 2);
                }
            }
            _ => {}
        }
    }
    let expected_offset = scrolled
        .unwrap_or_else(|| panic!("offscreen search did not reach pane.scroll receiving peer"));
    view.update(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref().unwrap();
        assert_eq!(
            surface.panes[0].scroll.unwrap().offset_from_bottom,
            expected_offset
        );
        assert_eq!(u64::from(this.find_highlights()[0].row), expected_offset);
    });
}
#[gpui::test]
fn delayed_wrong_boot_socket_reply_cannot_adopt_a_colliding_new_connection_id(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, old_receipts, release) = crate::find::peer::connect_delayed(true).unwrap();
    install(&view, cx, "old", client);
    open(&view, cx);
    edit(&view, cx, "needle");
    let request_id = |receipts: &Receiver<ClientMessage>| -> String {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let ClientMessage::ClientShellEndpointRequest { request, .. } = receipts
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                let request: serde_json::Value = serde_json::from_str(&request).unwrap();
                if request["method"] == "pane.copy_search" {
                    return request["id"].as_str().unwrap().to_owned();
                }
            }
        }
    };
    let old_id = request_id(&old_receipts);
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_find(window, cx)));
    let (client, new_receipts) = crate::find::peer::connect().unwrap();
    install(&view, cx, "new", client);
    open(&view, cx);
    edit(&view, cx, "日本語");
    matched(&view, cx);
    assert_eq!(
        request_id(&new_receipts),
        old_id,
        "controlled connections did not exercise colliding request IDs"
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let disconnected = view.update(cx, |this, cx| {
            this.poll_hidden(cx);
            !this.board.hidden["old"]
                .link
                .inbox
                .lock()
                .unwrap()
                .connected
        });
        if disconnected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "wrong-boot socket reply did not exercise SDK receiving reject"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    view.update(cx, |this, cx| {
        this.poll_find(cx);
        let bar = this.find.as_ref().unwrap();
        assert_eq!(bar.search.scope.host, "new");
        assert_eq!(bar.search.query, "日本語");
        assert_eq!(bar.search.state, State::Matches);
    });
}

#[test]
fn d1_peer_resize_owns_a_monotonic_surface_serial() {
    use sheprd_client::{ClientEvent, ConnectOptions};
    let (client, _receipts) = crate::find::peer::connect().unwrap();
    let surface = |client: &Client| {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let event = client
                .events
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|_| {
                    panic!("D1 resize did not produce an increasing surface revision")
                });
            if let ClientEvent::Surface(frame) = event {
                return frame;
            }
        }
    };
    assert_eq!(surface(&client).surface_revision, 1);
    for (cols, revision) in [(90, 2), (100, 3)] {
        let mut options = ConnectOptions::default();
        options.surface_size.cols = cols;
        client.handle.resize("boot-v1", options).unwrap();
        assert_eq!(
            surface(&client).surface_revision,
            revision,
            "D1 resize serial was not initialized to the installed frame"
        );
    }
}
