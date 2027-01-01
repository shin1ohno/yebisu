//! The production Herdr 1 client against the practice daemon.
use super::super::tests::{
    Rig, Viewer, commit, hosts_acts, inputs, key, phase, png, press, requests, rows, text,
};
use super::{super::shell, *};
use crate::{
    device_check::tap::{Tape, tests::turn},
    terminal_input::destination,
};
use sheprd_client::{
    Method, VersionMismatch,
    protocol::{
        ClientHostAppearance, ClientHostThemeUpdate, ClientKeyCode, ClientKeyKind,
        ClientMousePosition, write_message,
    },
};
use std::time::Duration;
use yebisu_check::event::{Event, KeyPhase};

const SHIFT: u8 = 1;
const CONTROL: u8 = 2;

fn wheel(kind: ClientMouseKind, lines: u16) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Mouse {
        kind,
        position: ClientMousePosition::Cell { column: 3, row: 4 },
        geometry: None,
        modifiers: 0,
        lines,
    }
}

fn focused(viewer: &Viewer) -> Option<String> {
    let snapshot = viewer.live.snapshot.as_ref()?;
    snapshot.focused_pane_id.clone()
}

#[test]
fn typing_reaches_the_shell_and_the_record_as_it_was_sent() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    assert!(app.live.connected && focused(&app).as_deref() == Some("p1"));
    app.input("p1", commit("echo "));
    app.input("p1", commit("日本語"));
    app.input("p1", press(ClientKeyCode::Enter, 0));
    app.wait_line("日本語");
    app.wait_line("h1/p1 $ echo 日本語");
    app.input("p1", press(ClientKeyCode::Char('c'), CONTROL));
    app.input("p1", press(ClientKeyCode::Enter, SHIFT));
    app.input("p1", phase(ClientKeyCode::Up, 0, ClientKeyKind::Repeat));
    app.input("p1", ClientPaneInputEvent::Paste("a\nb".into()));
    let at = |what: Received| ("h1/p1".to_owned(), what);
    assert_eq!(
        rig.received(7),
        [
            at(text("echo ")),
            at(text("日本語")),
            at(key("enter", KeyPhase::Down)),
            at(key("ctrl-c", KeyPhase::Down)),
            at(key("shift-enter", KeyPhase::Down)),
            at(key("up", KeyPhase::Repeat)),
            at(Received::Paste("a\nb".into())),
        ]
    );
}

#[test]
fn a_wide_character_is_spelled_as_the_daemon_does_in_frames_and_patches() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"shell","host":"h1","line":"cat"}"#);
    app.wait_line("h1/p1 $ cat");
    // Typing one word changes one row, so it comes as a patch: the second
    // cell of a wide character is empty there and a blank in a full frame.
    app.input("p1", commit("漢"));
    app.wait_line("漢");
    let second = |app: &Viewer| {
        let surface = app.live.surface.clone().unwrap_or_else(|| panic!("frame"));
        let at = surface.frame.cells.iter().position(|c| c.symbol == "漢");
        let at = at.unwrap_or_else(|| panic!("no 漢"));
        surface.frame.cells[at + 1].clone()
    };
    assert_eq!(
        (second(&app).symbol.as_str(), second(&app).skip),
        ("", false)
    );
    app.resize(60, 20);
    app.wait("the new size", |live| {
        live.surface.as_ref().is_some_and(|s| s.frame.width == 60)
    });
    assert_eq!(
        (second(&app).symbol.as_str(), second(&app).skip),
        (" ", false)
    );
}

#[test]
fn a_resize_is_answered_at_that_size_with_the_cursor_on_it() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.run("p1", "glyphs");
    app.wait("the glyphs", |live| {
        let surface = live.surface.as_ref();
        surface.is_some_and(|s| s.frame.cells.iter().any(|c| c.symbol == "\u{f013}"))
    });
    // A split and a popup keep to the size as well, down to one cell.
    let split = json!({"target_pane_id": "p1", "direction": "right"});
    app.request(Method::PaneSplit, split);
    rig.act(r#"{"do":"popup","host":"h1","show":true}"#);
    for (cols, height) in [(132, 50), (54, 13), (4, 2), (1, 1), (90, 30)] {
        app.resize(cols, height);
        app.wait("that size", |live| {
            let surface = live.surface.as_ref();
            surface.is_some_and(|s| (s.frame.width, s.frame.height) == (cols, height))
        });
        let surface = app.live.surface.clone().unwrap_or_else(|| panic!("frame"));
        let cursor = surface.frame.cursor.clone();
        assert!(cursor.is_none_or(|c| c.x < cols && c.y < height));
        assert_eq!(surface.panes.len(), 2);
        assert!(surface.popup.is_some());
        let shown = surface.panes.iter().find(|pane| pane.focused);
        let shown = shown.unwrap_or_else(|| panic!("no focused pane"));
        let rows = shown.scroll.map(|scroll| scroll.viewport_rows);
        assert_eq!(rows, Some(u64::from(shown.inner_rect.height)));
    }
    let events = rig.wait("resizes", |events| {
        requests(events, "h1").contains(&("resize", "90x30"))
    });
    let sizes: Vec<_> = (requests(&events, "h1").into_iter())
        .filter(|(method, _)| *method == "resize")
        .collect();
    assert_eq!(sizes[..2], [("resize", "132x50"), ("resize", "54x13")]);
    assert!(app.live.connected);
}

#[test]
fn split_zoom_focus_and_close_change_the_board_and_are_recorded() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let split = json!({"target_pane_id": "p1", "direction": "right", "focus": true});
    let answer = app.request(Method::PaneSplit, split);
    assert!(answer.get("error").is_none(), "{answer}");
    // The board came with its frame before the answer.
    assert_eq!(focused(&app).as_deref(), Some("p3"));
    let panes = app.panes();
    assert_eq!(panes.len(), 2);
    assert!(panes[1].focused && panes[1].inner_rect.x == panes[1].rect.x + 1);
    let title = |app: &Viewer, index: usize| {
        let area = app.panes()[index].inner_rect;
        let surface = app.live.surface.clone().unwrap_or_else(|| panic!("frame"));
        rows(&surface.frame, (area.x, area.y, area.width, area.height)).join("")
    };
    assert!(title(&app, 0).contains("h1/p1 $") && title(&app, 1).contains("h1/p3 $"));
    let zoom = json!({"pane_id": "p3", "mode": "toggle"});
    app.request(Method::PaneZoom, zoom.clone());
    assert_eq!(app.panes().len(), 1);
    app.request(Method::PaneZoom, zoom);
    let left = json!({"pane_id": "p3", "direction": "left"});
    app.request(Method::PaneFocusDirection, left);
    assert_eq!(focused(&app).as_deref(), Some("p1"));
    app.request(
        Method::TabCreate,
        json!({"workspace_id": "w1", "focus": true}),
    );
    assert_eq!(focused(&app).as_deref(), Some("p4"));
    app.request(Method::TabFocus, json!({"tab_id": "t1"}));
    app.request(Method::WorkspaceFocus, json!({"workspace_id": "w2"}));
    assert_eq!(focused(&app).as_deref(), Some("p2"));
    app.request(Method::PaneFocus, json!({"pane_id": "p1"}));
    app.request(Method::PaneClose, json!({"pane_id": "p1"}));
    assert_eq!(focused(&app).as_deref(), Some("p3"));
    app.request(Method::TabRename, json!({"tab_id": "t3", "label": "新"}));
    app.request(Method::TabClose, json!({"tab_id": "t3"}));
    let events = rig.events();
    assert_eq!(
        requests(&events, "h1"),
        [
            ("attach", ""),
            ("pane.split", "p1"),
            ("pane.zoom", "p3"),
            ("pane.zoom", "p3"),
            ("pane.focus_direction", "p3"),
            ("tab.create", "w1"),
            ("tab.focus", "t1"),
            ("workspace.focus", "w2"),
            ("pane.focus", "p1"),
            ("pane.close", "p1"),
            ("tab.rename", "t3"),
            ("tab.close", "t3"),
        ]
    );
}

#[test]
fn another_controller_moves_the_focus_and_late_text_is_seen_where_it_went() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let before = destination(&app.live, 1);
    rig.act(r#"{"do":"focus_pane","host":"h1","pane":"p2"}"#);
    app.wait("the other pane", |live| {
        live.snapshot
            .as_ref()
            .is_some_and(|s| s.focused_pane_id.as_deref() == Some("p2"))
            && live
                .surface
                .as_ref()
                .is_some_and(|s| s.panes[0].pane_id == "p2")
    });
    // Recorded before it was sent, so nothing the app does about it is earlier.
    assert_eq!(hosts_acts(&rig.events(), "h1"), ["focus_pane p2"]);
    assert_ne!(destination(&app.live, 1), before);
    // An app that did not notice would still send to p1: the record says so.
    app.input("p1", commit("late"));
    app.input("p9", commit("nowhere"));
    assert_eq!(
        rig.received(2),
        [
            ("h1/p1".to_owned(), text("late")),
            ("h1/p9".to_owned(), text("nowhere"))
        ]
    );
    rig.act(r#"{"do":"focus_pane","host":"h1","pane":"p9"}"#);
    rig.wait_did("h1", "failed focus_pane p9");
    assert_eq!(
        hosts_acts(&rig.events(), "h1"),
        ["focus_pane p2", "failed focus_pane p9"]
    );
}

#[test]
fn a_popup_opens_is_replaced_and_closes_with_its_own_shell() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let popup = |live: &crate::live::Live| {
        let surface = live.surface.as_ref()?;
        surface
            .popup
            .as_ref()
            .map(|popup| popup.terminal_id.clone())
    };
    let show = r#"{"do":"popup","host":"h1","show":true}"#;
    rig.act(show);
    app.wait("the popup", |live| popup(live).as_deref() == Some("popup"));
    let surface = app.live.surface.clone().unwrap_or_else(|| panic!("frame"));
    let shown = surface.popup.as_ref().unwrap_or_else(|| panic!("popup"));
    assert!(shown.frame.width < surface.frame.width && shown.frame.cursor.is_some());
    assert!(surface.frame.cursor.is_none(), "one cursor");
    let send = |app: &Viewer, id: &str, event| {
        let handle = &app.client.handle;
        let sent = handle.send_popup_input(&app.boot, id, [event]);
        sent.unwrap_or_else(|e| panic!("{id}: {e}"));
    };
    send(&app, "popup", commit("echo in"));
    send(&app, "popup", press(ClientKeyCode::Enter, 0));
    app.wait("its shell", |live| {
        let shown = live.surface.as_ref().and_then(|s| s.popup.as_ref());
        shown.is_some_and(|p| {
            rows(&p.frame, (0, 0, p.frame.width, p.frame.height)).contains(&"in".to_owned())
        })
    });
    rig.act(show);
    app.wait("another popup", |live| {
        popup(live).as_deref() == Some("popup2")
    });
    rig.act(r#"{"do":"popup","host":"h1","show":false}"#);
    app.wait("no popup", |live| {
        live.surface.as_ref().is_some_and(|s| s.popup.is_none())
    });
    // What comes for a popup that is gone is still recorded.
    send(&app, "popup2", commit("late"));
    let got = rig.received(3);
    assert_eq!(got[0], ("h1/popup".to_owned(), text("echo in")));
    assert_eq!(got[2], ("h1/popup2".to_owned(), text("late")));
    assert_eq!(
        hosts_acts(&rig.events(), "h1"),
        ["popup", "popup", "popup off"]
    );
}

#[test]
fn a_dropped_host_is_away_until_it_is_restored_and_replays_nothing() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.input("p1", commit("before"));
    app.wait_line("h1/p1 $ before");
    rig.act(r#"{"do":"drop","host":"h1"}"#);
    app.wait("the loss", |live| !live.connected);
    assert!(app.live.version_mismatch.get().is_none(), "a plain loss");
    let sent = app
        .client
        .handle
        .send_input(&app.boot, "p1", [commit("gone")]);
    assert!(sent.is_err());
    for _ in 0..3 {
        let refused = super::super::dial_herdr1("h1");
        assert!(refused.is_err_and(|error| error.to_string().contains("h1")));
    }
    rig.act(r#"{"do":"restore","host":"h1"}"#);
    rig.wait_did("h1", "restore");
    let mut again = Viewer::dial("h1");
    assert_eq!(again.boot, app.boot, "the daemon went on running");
    again.wait_line("h1/p1 $ before");
    again.input("p1", commit("+after"));
    again.wait_line("h1/p1 $ before+after");
    let events = rig.events();
    assert_eq!(inputs(&events).len(), 2);
    // The loss was the host's doing, so it records no detach.
    assert_eq!(requests(&events, "h1"), [("attach", ""), ("attach", "")]);
    again.client.handle.disconnect();
    rig.wait("the detach", |events| {
        requests(events, "h1").last() == Some(&("detach", ""))
    });
}

/// The client takes an end before the welcome for a version mismatch, at which
/// the app stops for good, so a host that goes away during the dial still
/// welcomes the app and then hangs up.
#[test]
fn a_host_dropped_during_the_dial_is_a_plain_loss() {
    let rig = Rig::start();
    let stream = rig.practice.dial("h1", super::super::HERDR1);
    let stream = stream.map(super::super::Dialed::wait);
    let stream = stream.unwrap_or_else(|e| panic!("{e}"));
    rig.act(r#"{"do":"drop","host":"h1"}"#);
    rig.wait_did("h1", "drop");
    let client = sheprd_client::connect_with_connector(
        sheprd_client::ConnectTarget::Local,
        sheprd_client::ConnectOptions::default(),
        true,
        move |_, _| Ok(stream),
    );
    let client = client.unwrap_or_else(|e| panic!("{e}"));
    let (mut live, mut welcomed) = (crate::live::Live::default(), false);
    while let Ok(event) = client.events.recv_timeout(Duration::from_secs(20)) {
        welcomed |= matches!(event, sheprd_client::ClientEvent::Connected(_));
        live.apply(event);
    }
    assert!(welcomed && !live.connected && live.snapshot.is_none());
    assert_eq!(live.version_mismatch.get(), None);
}

#[test]
fn a_restart_ends_the_connection_and_brings_a_new_boot_and_fresh_programs() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let split = json!({"target_pane_id": "p1", "direction": "down"});
    app.request(Method::PaneSplit, split);
    app.input("p1", commit("typed"));
    rig.received(1);
    rig.act(r#"{"do":"restart","host":"h1"}"#);
    app.wait("the end", |live| !live.connected);
    let mut again = Viewer::dial("h1");
    assert_ne!(again.boot, app.boot);
    assert_eq!(again.panes().len(), 1);
    again.wait_line("h1/p1 $");
    // Input of the old boot never leaves the client.
    let old = again
        .client
        .handle
        .send_input(&app.boot, "p1", [commit("old")]);
    assert!(old.is_ok(), "queued");
    again.input("p1", commit("new"));
    again.wait_line("h1/p1 $ new");
    assert_eq!(rig.received(2)[1].1, text("new"));
}

#[test]
fn an_incompatible_host_is_a_version_mismatch_until_it_is_none() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"incompatible","host":"h1","on":true}"#);
    app.wait("the end", |live| !live.connected);
    let client = super::super::dial_herdr1("h1").unwrap_or_else(|e| panic!("{e}"));
    let mut live = crate::live::Live::default();
    while let Ok(event) = client.events.recv_timeout(Duration::from_secs(20)) {
        live.apply(event);
    }
    assert!(!live.connected);
    assert!(matches!(
        live.version_mismatch.get(),
        Some(VersionMismatch::ClientOutdated { .. })
    ));
    rig.act(r#"{"do":"incompatible","host":"h1","on":false}"#);
    rig.wait_did("h1", "incompatible off");
    assert!(Viewer::dial("h1").live.connected);
}

#[test]
fn a_delayed_answer_comes_late_and_input_does_not_wait_for_it() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"delay","host":"h1","ms":400}"#);
    rig.wait_did("h1", "delay 400");
    let begun = Instant::now();
    let split = json!({"target_pane_id": "p1", "direction": "right", "focus": true});
    let sent = app
        .client
        .handle
        .request(&app.boot, Method::PaneSplit, split);
    assert!(sent.is_ok());
    app.input("p1", commit("meanwhile"));
    app.wait_line("h1/p1 $ meanwhile");
    assert_eq!(app.panes().len(), 1, "the split waits");
    app.wait("the split", |live| {
        live.surface.as_ref().is_some_and(|s| s.panes.len() == 2)
    });
    assert!(begun.elapsed() >= Duration::from_millis(400));
    // The request was recorded when it came, not when it was answered.
    let events = rig.events();
    let position = |what: &dyn Fn(&Event) -> bool| events.iter().position(what);
    let request =
        position(&|e| matches!(e, Event::Request { method, .. } if method == "pane.split"));
    let input = position(&|e| matches!(e, Event::Received { .. }));
    assert!(request.is_some() && request < input);
}

#[test]
fn a_refused_command_changes_nothing_and_the_next_one_works() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"refuse","host":"h1"}"#);
    rig.wait_did("h1", "refuse");
    let split = json!({"target_pane_id": "p1", "direction": "right"});
    // What the app only reads is no command to refuse.
    let scroll = json!({"pane_id": "p1", "offset_from_bottom": 0});
    assert!(
        app.request(Method::PaneScroll, scroll)
            .get("error")
            .is_none()
    );
    let refused = app.request(Method::PaneSplit, split.clone());
    assert_eq!(refused["error"]["code"], "refused");
    assert_eq!(app.panes().len(), 1);
    assert!(app.request(Method::PaneSplit, split).get("error").is_none());
    assert_eq!(app.panes().len(), 2);
    assert_eq!(
        hosts_acts(&rig.events(), "h1"),
        ["refuse", "refused pane.split"]
    );
}

#[test]
fn the_app_is_told_when_a_program_wants_every_key() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    assert!(!app.live.keyboard_report_all);
    app.run("p1", "keys");
    app.wait("report-all", |live| live.keyboard_report_all);
    for kind in [
        ClientKeyKind::Press,
        ClientKeyKind::Repeat,
        ClientKeyKind::Release,
    ] {
        app.input("p1", phase(ClientKeyCode::Char('c'), CONTROL, kind));
    }
    app.wait_line("release ctrl-c");
    let phases: Vec<_> = rig.received(5)[2..]
        .iter()
        .map(|(_, w)| w.clone())
        .collect();
    assert_eq!(
        phases,
        [KeyPhase::Down, KeyPhase::Repeat, KeyPhase::Up].map(|phase| key("ctrl-c", phase))
    );
    // Another pane's program did not ask; coming back it still does.
    rig.act(r#"{"do":"focus_pane","host":"h1","pane":"p2"}"#);
    app.wait("plain keys", |live| !live.keyboard_report_all);
    rig.act(r#"{"do":"focus_pane","host":"h1","pane":"p1"}"#);
    app.wait("report-all again", |live| live.keyboard_report_all);
    app.input("p1", commit("q"));
    app.wait("the end of keys", |live| !live.keyboard_report_all);
    // A gesture that is done again asks again; once off is off.
    rig.act(r#"{"do":"report_keys","host":"h1","on":true}"#);
    rig.act(r#"{"do":"report_keys","host":"h1","on":true}"#);
    app.wait("the act", |live| live.keyboard_report_all);
    rig.act(r#"{"do":"report_keys","host":"h1","on":false}"#);
    app.wait("the act's end", |live| !live.keyboard_report_all);
}

#[test]
fn an_image_is_recorded_by_its_pixels_and_its_path_is_typed() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    let image = png(37, 21);
    let bytes = image.len() as u64;
    let paste = |data: Vec<u8>| {
        let target = ClientClipboardImageTarget::Pane("p1".into());
        let handle = &app.client.handle;
        let upload = handle.reserve_clipboard_image(&app.boot, target);
        let upload = upload.unwrap_or_else(|e| panic!("{e}"));
        let cancel = upload.cancellation_handle();
        upload
            .complete("png", data)
            .unwrap_or_else(|e| panic!("{e}"));
        while !cancel.is_finished() {
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    paste(image);
    let (width, height) = (37, 21);
    let expected = Received::Image {
        bytes,
        width,
        height,
    };
    assert_eq!(rig.received(1)[0], ("h1/p1".to_owned(), expected));
    paste(b"no picture".to_vec());
    assert_eq!(rig.received(2)[1].1, chord::raw(b"no picture"));
    app.wait_line("h1/p1 $ /practice/paste.png");
}

#[test]
fn the_history_scrolls_by_wheel_and_request_and_is_searched() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.run("p1", "flood 100");
    app.wait_line("00000100 続けて出力しています flood");
    app.wait("the prompt", |live| {
        live.surface
            .as_ref()
            .is_some_and(|s| rows(&s.frame, (0, 0, 79, 24)).contains(&"h1/p1 $".to_owned()))
    });
    let scroll = |app: &Viewer| app.panes()[0].scroll.unwrap_or_else(|| panic!("scroll"));
    assert!(scroll(&app).max_offset_from_bottom > 70);
    assert_eq!(scroll(&app).viewport_rows, 24);
    app.input("p1", wheel(ClientMouseKind::ScrollUp, 30));
    app.wait("the wheel", |live| {
        let pane = live.surface.as_ref().map(|s| s.panes[0].clone());
        pane.and_then(|pane| pane.scroll)
            .is_some_and(|s| s.offset_from_bottom == 30)
    });
    let revision = app.panes()[0].content_revision;
    let params = json!({"pane_id": "p1", "query": "00000050", "direction": "backward",
        "cursor": {"row": 200, "col": 0}, "content_revision": revision});
    let answer = app.request(Method::PaneCopySearch, params.clone());
    let found = sheprd_client::scrollback::decode_copy_search(&answer);
    let found = found.unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((found.total, found.current_global), (1, Some(0)));
    // Line 50 is behind the greeting and the command.
    assert_eq!(found.current_match().map(|m| m.start.row), Some(51));
    let to = json!({"pane_id": "p1", "offset_from_bottom": 0});
    app.request(Method::PaneScroll, to);
    assert_eq!(scroll(&app).offset_from_bottom, 0);
    let stale = json!({"content_revision": revision + 2});
    let mut params = params;
    params["content_revision"] = stale["content_revision"].clone();
    let answer = app.request(Method::PaneCopySearch, params);
    assert_eq!(answer["error"]["code"], "stale_content");
    // No program got a wheel turn that scrolled the view.
    let events = rig.events();
    assert_eq!(inputs(&events).len(), 2);
    assert!(requests(&events, "h1").contains(&("pane.wheel", "p1")));
    // One that reads the mouse does get it.
    rig.act("{\"do\":\"print\",\"host\":\"h1\",\"text\":\"\\u001b[?1000h\"}");
    app.wait("mouse", |live| {
        live.surface
            .as_ref()
            .is_some_and(|s| s.panes[0].mouse_reporting)
    });
    app.input("p1", wheel(ClientMouseKind::ScrollUp, 1));
    assert_eq!(rig.received(3)[2].1, chord::raw(b"\x1b[<64;4;5M"));
}

#[test]
fn a_wrapped_address_is_resolved_over_every_row() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    rig.act(r#"{"do":"shell","host":"h1","line":"links"}"#);
    app.wait("the links", |live| {
        live.surface
            .as_ref()
            .is_some_and(|s| !s.frame.hyperlinks.is_empty())
    });
    let row = app
        .lines()
        .iter()
        .position(|row| row.starts_with("http://"));
    let row = row.unwrap_or_else(|| panic!("no address"));
    let params = json!({"pane_id": "p1", "viewport_row": row + 1, "col": 0});
    let answer = app.request(Method::PaneLinkResolve, params);
    let regions = answer["result"]["regions"].as_array().map(Vec::len);
    // The long one, which starts its line, over every row it takes.
    let long = shell::print::link("long").unwrap_or_default();
    let width = usize::from(app.panes()[0].inner_rect.width);
    assert_eq!(regions, Some(long.len().div_ceil(width)), "{answer}");
}

#[test]
fn sustained_output_arrives_whole_while_typing_goes_on() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.run("p1", "flood 4000");
    for _ in 0..50 {
        app.input("p1", phase(ClientKeyCode::Up, 0, ClientKeyKind::Repeat));
    }
    app.wait_line("00004000 続けて出力しています flood");
    assert_eq!(rig.received(52).len(), 52);
    assert!(app.live.connected);
}

#[test]
fn a_program_that_exits_closes_its_pane() {
    let rig = Rig::start();
    let mut app = Viewer::dial("h1");
    app.run("p1", "exit");
    app.wait("the other pane", |live| {
        live.surface
            .as_ref()
            .is_some_and(|s| s.panes[0].pane_id == "p2")
    });
    app.run("p2", "exit");
    app.wait("an empty board", |live| {
        live.surface.as_ref().is_some_and(|s| s.panes.is_empty())
    });
    assert!(app.live.connected && destination(&app.live, 1).is_none());
    // An act that found no program must not look done.
    for (act, did) in [
        (r#"{"do":"shell","host":"h1","line":"cat"}"#, "shell cat"),
        (r#"{"do":"print","host":"h1","text":"x"}"#, "print"),
        (
            r#"{"do":"report_keys","host":"h1","on":true}"#,
            "report_keys",
        ),
    ] {
        rig.act(act);
        rig.wait_did("h1", &format!("failed {did}"));
        assert!(!hosts_acts(&rig.events(), "h1").contains(&did));
    }
    // Restart brings the two panes back for the next gesture.
    rig.act(r#"{"do":"restart","host":"h1"}"#);
    app.wait("the end", |live| !live.connected);
    assert_eq!(focused(&Viewer::dial("h1")).as_deref(), Some("p1"));
}

/// A message can still be on its way when the host breaks the link. It was
/// sent, so it shows; it must not reach the programs that come next.
#[test]
fn what_a_broken_link_still_brings_is_recorded_and_not_done() {
    let _turn = turn();
    let tape = Tape::start();
    let mut daemon = Herdr1::new("h1", Shared::default());
    let (mut app, end) = UnixStream::pair().unwrap_or_else(|e| panic!("{e}"));
    // The app reads on until the link ends; macOS has no room for a frame.
    let _reader = std::thread::spawn(move || io::copy(&mut app, &mut io::sink()));
    let link = Link::new(1, end).unwrap_or_else(|e| panic!("{e}"));
    assert!(daemon.dialed(link).is_some());
    let hello = json!({"generation": ENDPOINT_PROTOCOL_GENERATION,
        "cell_width_px": 8, "cell_height_px": 16,
        "surface_size": {"cols": 80, "rows": 24}, "pixel_mouse": false,
        "direct_graphics": false, "endpoint_keybindings": false,
        "mouse_capture": false});
    let send = |daemon: &mut Herdr1, message| {
        daemon.message(1, Mail::Message(Box::new(message)));
        daemon.tick(Instant::now());
    };
    let request = |id: u32, pane: &str| ClientMessage::ClientShellEndpointRequest {
        boot_id: "h1-boot-1".into(),
        request: json!({"id": id.to_string(), "method": "pane.close",
            "params": {"pane_id": pane}})
        .to_string(),
    };
    send(
        &mut daemon,
        ClientMessage::EndpointControl {
            kind: ENDPOINT_HELLO_KIND.into(),
            data: hello.to_string(),
        },
    );
    send(&mut daemon, request(1, "p2"));
    assert!(!daemon.panes.contains_key("p2"), "a live link's command");
    daemon.act(&Act::Restart { host: "h1".into() });
    send(&mut daemon, request(2, "p1"));
    send(
        &mut daemon,
        ClientMessage::ClientShellPaneInput {
            pane_id: "p1".into(),
            events: vec![commit("late")],
        },
    );
    let shown = daemon.panes.get("p1").map(|pane| pane.screen.text());
    let shown = shown.unwrap_or_else(|| panic!("p1 was closed"));
    assert!(!shown.concat().contains("late"), "{shown:?}");
    let events: Vec<Event> = tape.take().into_iter().map(|(_, event)| event).collect();
    assert_eq!(
        requests(&events, "h1")[1..],
        [("pane.close", "p2"), ("pane.close", "p1")]
    );
    assert_eq!(inputs(&events), [("h1/p1".to_owned(), text("late"))]);
}

/// Whatever the wire can carry leaves a mark in the record, also what this
/// app never sends and what is no message at all.
#[test]
fn nothing_that_arrives_is_left_unrecorded() {
    let rig = Rig::start();
    let dial = || {
        let stream = rig.practice.dial("h1", super::super::HERDR1);
        let stream = stream.map(super::super::Dialed::wait);
        stream.unwrap_or_else(|e| panic!("{e}"))
    };
    let size = ClientSurfaceSize { cols: 80, rows: 24 };
    let position = ClientMousePosition::Cell { column: 0, row: 0 };
    let messages = [
        ClientMessage::TerminalHello {
            version: 1,
            cols: 80,
            rows: 24,
            cell_width_px: 0,
            cell_height_px: 0,
            pixel_mouse: false,
        },
        ClientMessage::Input {
            data: b"ab\x03".to_vec(),
        },
        ClientMessage::ClipboardImage {
            target: ClientClipboardImageTarget::DirectTerminal,
            extension: "png".into(),
            data: vec![1, 2, 3],
        },
        ClientMessage::Resize {
            cols: 80,
            rows: 24,
            cell_width_px: 0,
            cell_height_px: 0,
            pixel_mouse: false,
        },
        ClientMessage::Detach,
        ClientMessage::AttachTerminal {
            terminal_id: "p1".into(),
            takeover: false,
        },
        ClientMessage::ObserveTerminal {
            target: "p1".into(),
        },
        ClientMessage::ControlTerminal {
            target: "p1".into(),
            takeover: false,
        },
        ClientMessage::GraphicsTransmissionStarted {
            transfer_id: 1,
            image_id: 1,
        },
        ClientMessage::GraphicsTransmissionResult {
            transfer_id: 1,
            image_id: 1,
            success: false,
        },
        ClientMessage::ClientShellHello {
            version: 1,
            cell_width_px: 0,
            cell_height_px: 0,
            surface_size: size,
            pixel_mouse: false,
            direct_graphics: false,
            endpoint_keybindings: false,
            mouse_capture: false,
        },
        ClientMessage::AttachScroll {
            source: sheprd_client::protocol::AttachScrollSource::Wheel,
            direction: sheprd_client::protocol::AttachScrollDirection::Up,
            lines: 1,
            column: None,
            row: None,
            modifiers: 0,
        },
        ClientMessage::AttachMouse {
            kind: ClientMouseKind::Moved,
            position,
            geometry: None,
            modifiers: 0,
            lines: 1,
        },
        ClientMessage::ClientShellResize {
            cell_width_px: 0,
            cell_height_px: 0,
            surface_size: size,
            pixel_mouse: false,
        },
        ClientMessage::ClientShellPaneInput {
            pane_id: "p1".into(),
            events: vec![commit("x"), wheel(ClientMouseKind::Moved, 1)],
        },
        ClientMessage::ClientShellPopupInput {
            terminal_id: "popup".into(),
            events: vec![wheel(ClientMouseKind::ScrollUp, 1)],
        },
        ClientMessage::ClientShellEndpointRequest {
            boot_id: "h1-boot-1".into(),
            request: "no json".into(),
        },
        ClientMessage::ClientShellHostTheme {
            update: ClientHostThemeUpdate::Appearance(ClientHostAppearance::Dark),
        },
        ClientMessage::ClientShellFocus { focused: false },
        ClientMessage::ClientShellMouseCapture { enabled: true },
        ClientMessage::EndpointControl {
            kind: "endpoint.health.ping.v1".into(),
            data: String::new(),
        },
    ];
    let mut stream = dial();
    let count = |events: &[Event]| {
        let marks = events
            .iter()
            .filter(|event| matches!(event, Event::Received { .. } | Event::Request { .. }));
        marks.count()
    };
    let mut before = 0;
    for message in &messages {
        let written = write_message(&mut stream, message, MAX_CLIPBOARD_IMAGE_FRAME_SIZE);
        written.unwrap_or_else(|e| panic!("{e}"));
        // One mark for each input a message carries.
        let marks = match message {
            ClientMessage::Input { .. } => 2,
            ClientMessage::ClientShellPaneInput { events, .. } => events.len(),
            _ => 1,
        };
        let events = rig.wait(&name(message), |events| count(events) >= before + marks);
        before += marks;
        assert_eq!(count(&events), before, "{message:?}: {events:#?}");
    }
    // Bytes that are no message: recorded, and the host hangs up.
    use std::io::Write as _;
    for junk in [
        &b"\x03\0\0\0\xff\xff\xff"[..],
        b"\xff\xff\xff\xff",
        b"\0\0\0\0",
    ] {
        let mut stream = dial();
        stream.write_all(junk).unwrap_or_else(|e| panic!("{e}"));
        let events = rig.wait("junk", |events| count(events) > before);
        before = count(&events);
        let last = inputs(&events).pop();
        assert_eq!(last.map(|(at, _)| at).as_deref(), Some("h1/wire"));
        assert_eq!(stream.read(&mut [0; 1]).ok(), Some(0), "still connected");
    }
}
