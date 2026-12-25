//! What happens to a message on its way when the person goes on: taps the
//! terminal, turns the iPad, opens another sheet, or loses the connection.
use super::*;
use crate::{core_mock::paste::Probe, shell::compose_sheet::host_files::HostFile};
use gpui::{Modifiers, VisualTestContext};
use sheprd_client::{
    Client, ConnectOptions, ConnectTarget, Stream,
    protocol::{endpoint::*, *},
};
use std::{
    sync::{Arc, mpsc},
    time::Duration,
};
use yebisu_parity::compose::{Phase, SendFailure};

const WAIT: Duration = Duration::from_secs(30);

/// A message with one photo on its way to Herdr 1. Its upload ends with the
/// next `()`.
fn uploading_1(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> mpsc::Sender<()> {
    let (finish, finished) = mpsc::channel();
    let finished = Arc::new(std::sync::Mutex::new(finished));
    view.update(cx, |this, _| {
        this.shell.compose.host_files = Some(Arc::new(move |_: HostFile<'_>, _| {
            let finished = finished.lock().unwrap_or_else(|error| error.into_inner());
            // Without a limit: the test can take long to type. One that ends
            // early drops the sender, which ends this too.
            finished
                .recv()
                .map(|()| "/tmp/photo.png".into())
                .map_err(|_| SendFailure::TimedOut)
        }));
    });
    start(view, cx);
    finish
}

fn start(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    open(view, cx);
    type_text(view, cx, "look");
    room::paste_picture(cx);
    press_return(view, cx, true);
    tap(cx, "compose-send");
    until(view, cx, |this| {
        this.compose_phase() == Some(Phase::Uploading)
    });
}

/// The same to Herdr 2; its upload ends when `finish_2` is called.
fn uploading_2(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext, Peer, Probe) {
    let probe = Probe {
        bracketed: true,
        ..Default::default()
    };
    probe.lock().replies.push_back(None);
    let (view, cx, peer) = connected_to(cx, true, probe.clone());
    start(&view, cx);
    until(&view, cx, |_| probe.lock().puts.len() == 1);
    (view, cx, peer, probe)
}

fn finish_2(probe: &Probe) {
    let mut state = probe.lock();
    let size = state.puts[0]["bytes"].as_array().map_or(0, Vec::len);
    let answer = serde_json::json!({"path": "/tmp/photo.png", "bytes": size});
    state.releases.push((0, answer));
}

const SENT: [&str; 2] = ["paste:look /tmp/photo.png", "key:enter"];

/// Taps the middle of the terminal, as after every message.
fn tap_terminal(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    cx.simulate_click(point(px(600.), px(400.)), Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn a_tap_on_the_terminal_does_not_stop_the_upload(cx: &mut TestAppContext) {
    {
        let (view, cx, peer, probe) = uploading_2(cx);
        cx.simulate_input("a");
        tap_terminal(cx);
        cx.simulate_input("b");
        finish_2(&probe);
        let mut all = SENT.map(String::from).to_vec();
        all.extend(["text:a".into(), "text:b".into()]);
        assert_eq!(peer.wait(&view, cx, 4), all);
    }
    let (view, cx, peer) = connected(cx, false);
    let finish = uploading_1(&view, cx);
    cx.simulate_input("a");
    tap_terminal(cx);
    cx.simulate_input("b");
    let _ = finish.send(());
    let mut all = SENT.map(String::from).to_vec();
    all.extend(["text:a".into(), "text:b".into()]);
    assert_eq!(peer.wait(&view, cx, 4), all);
}

/// Text on the screen can be selected and copied while the photos go up.
#[gpui::test]
fn select_does_not_stop_the_upload(cx: &mut TestAppContext) {
    let selects = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.toggle_selection());
        assert!(view.read_with(cx, |this, _| this.handoff.select_mode));
    };
    // Longer than a message waits for its terminal.
    let read = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        for _ in 0..200 {
            tick(view, cx);
        }
    };
    {
        let (view, cx, peer, probe) = uploading_2(cx);
        selects(&view, cx);
        finish_2(&probe);
        read(&view, cx);
        assert_eq!(peer.wait(&view, cx, 2), SENT);
        assert!(view.read_with(cx, |this, _| this.handoff.select_mode));
    }
    let (view, cx, peer) = connected(cx, false);
    let finish = uploading_1(&view, cx);
    selects(&view, cx);
    let _ = finish.send(());
    read(&view, cx);
    assert_eq!(peer.wait(&view, cx, 2), SENT);
}

/// The keyboard goes down after Send, or the iPad is turned.
#[gpui::test]
fn a_new_size_does_not_stop_a_message(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        for (count, height) in [900., 1000., 800., 1000.].into_iter().enumerate() {
            open(&view, cx);
            let text = format!("message {count}");
            type_text(&view, cx, &text);
            press_return(&view, cx, true);
            tap(cx, "compose-send");
            cx.simulate_resize(size(px(1200.), px(height)));
            cx.simulate_input("n");
            assert_eq!(
                peer.wait(&view, cx, 3),
                [&format!("paste:{text}"), "key:enter", "text:n"],
                "core {core}"
            );
            settle(&view, cx);
            assert_eq!(view.read_with(cx, |this, _| failure(this)), None);
        }
    }
}

#[gpui::test]
fn a_new_size_does_not_stop_the_upload(cx: &mut TestAppContext) {
    {
        let (view, cx, peer, probe) = uploading_2(cx);
        cx.simulate_input("a");
        cx.simulate_resize(size(px(1000.), px(700.)));
        for _ in 0..10 {
            tick(&view, cx);
        }
        cx.simulate_input("b");
        finish_2(&probe);
        assert_eq!(peer.wait(&view, cx, 4)[..2], SENT);
    }
    let (view, cx, peer) = connected(cx, false);
    let finish = uploading_1(&view, cx);
    cx.simulate_input("a");
    cx.simulate_resize(size(px(1000.), px(700.)));
    for _ in 0..10 {
        tick(&view, cx);
    }
    cx.simulate_input("b");
    let _ = finish.send(());
    let mut all = SENT.map(String::from).to_vec();
    all.extend(["text:a".into(), "text:b".into()]);
    assert_eq!(peer.wait(&view, cx, 4), all);
}

/// An agent opens a pane beside its own while the photos go up.
#[gpui::test]
fn a_new_pane_beside_it_does_not_stop_the_upload(cx: &mut TestAppContext) {
    let (view, cx, peer, probe) = uploading_2(cx);
    let front = |this: &Smoke| {
        let live = &this.terminal.live;
        let pane = live.snapshot.as_ref()?.focused_pane_id.clone()?;
        Some((live.input_epoch, pane))
    };
    let before = view.read_with(cx, |this, _| front(this));
    view.update(cx, |this, _| {
        this.core_command(crate::core::Command::Split);
        this.core_command(crate::core::Command::Focus(0));
    });
    // The two are one change for the app.
    std::thread::sleep(Duration::from_millis(500));
    until(&view, cx, |this| front(this) != before);
    let after = view.read_with(cx, |this, _| front(this));
    assert_eq!(
        after.map(|(_, pane)| pane),
        before.map(|(_, pane)| pane),
        "fixture"
    );
    finish_2(&probe);
    assert_eq!(peer.wait(&view, cx, 2), SENT);
}

/// Puts another pane in front, as the host does when someone else works there.
fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str) {
    view.update(cx, |this, _| {
        for live in [
            &mut this.terminal.live,
            &mut *this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        ] {
            let snapshot = live.snapshot.as_mut().map(Arc::make_mut);
            snapshot
                .unwrap_or_else(|| panic!("no snapshot"))
                .focused_pane_id = Some(pane.into());
        }
    });
}

#[gpui::test]
fn a_message_never_goes_to_the_pane_that_comes_in_front(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let first = view.read_with(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        snapshot
            .and_then(|snapshot| snapshot.focused_pane_id.clone())
            .unwrap_or_default()
    });
    let finish = uploading_1(&view, cx);
    focus(&view, cx, "w1:p9");
    tick(&view, cx);
    let _ = finish.send(());
    settle(&view, cx);
    assert_eq!(peer.received(&view, cx), [""; 0]);
    view.read_with(cx, |this, _| {
        assert_eq!(failure(this), Some(SendFailure::TargetChanged));
        assert!(!this.compose_has_draft(), "the draft is of the other pane");
    });
    // It does not go by itself when its pane is back.
    focus(&view, cx, &first);
    assert_eq!(peer.received(&view, cx), [""; 0]);
    let field = open(&view, cx);
    assert_eq!(text(&view, cx), "look");
    assert_eq!(
        field.read_with(cx, |field, _| field.composer().view().photos.len()),
        1
    );
}

/// The photos go over a connection of their own, which outlives the other.
#[gpui::test]
fn an_upload_goes_on_through_a_new_connection(cx: &mut TestAppContext) {
    let (view, cx, old) = connected(cx, false);
    let finish = uploading_1(&view, cx);
    let peer = edges::reconnect(&view, cx);
    for _ in 0..5 {
        tick(&view, cx);
    }
    let _ = finish.send(());
    assert_eq!(peer.wait(&view, cx, 2), SENT);
    assert_eq!(old.received(&view, cx), [""; 0]);
}

/// A long upload, and a person who already types the next command.
#[gpui::test]
fn everything_typed_behind_a_message_follows_it(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let finish = uploading_1(&view, cx);
    let typed = "next ".repeat(100);
    for letter in typed.split_inclusive(|_| true) {
        cx.simulate_input(letter);
    }
    let _ = finish.send(());
    let mut received = peer.wait(&view, cx, 3);
    let text = |inputs: &[String]| inputs.concat().replace("text:", "");
    let deadline = Instant::now() + WAIT;
    while text(&received[2..]).len() < typed.len() && Instant::now() < deadline {
        received.extend(peer.received(&view, cx));
    }
    assert_eq!(received[..2], SENT);
    assert_eq!(text(&received[2..]), typed);
}

/// Arrow keys do not join. When no more fit, the message and the first ones
/// still go, and nothing overtakes them.
#[test]
fn a_full_queue_behind_a_message_drops_neither_it_nor_the_first_keys() {
    let key = || crate::terminal_input::GeneratedInput {
        destination: Destination {
            generation: 1,
            epoch: 1,
            boot: "boot".into(),
            target: InputTarget::Pane("p".into()),
        },
        event: ClientPaneInputEvent::TextCommit("\u{1b}[A".into()),
    };
    let mut handoff = crate::handoff::Handoff {
        message: true,
        preparing: true,
        ..Default::default()
    };
    for _ in 0..crate::handoff::EVENT_LIMIT {
        assert!(handoff.hold(key()));
    }
    for _ in 0..2 {
        assert!(!handoff.hold(key()));
        assert!(handoff.preparing, "a later key would overtake the message");
        assert_eq!(handoff.held.len(), crate::handoff::EVENT_LIMIT);
    }
}

/// Settings is a look at something else, not another terminal.
#[gpui::test]
fn a_sheet_over_the_terminal_does_not_stop_the_upload(cx: &mut TestAppContext) {
    {
        let (view, cx, peer, probe) = uploading_2(cx);
        view.update_in(cx, |this, window, cx| this.begin_settings_modal(window, cx));
        tick(&view, cx);
        finish_2(&probe);
        assert_eq!(peer.wait(&view, cx, 1), SENT[..1]);
        view.update_in(cx, |this, window, cx| this.end_settings_modal(window, cx));
        settle(&view, cx);
        assert!(view.read_with(cx, |this, _| this.shell.compose.desk.drafts().is_empty()));
    }
    let (view, cx, peer) = connected(cx, false);
    let finish = uploading_1(&view, cx);
    view.update_in(cx, |this, window, cx| this.begin_settings_modal(window, cx));
    tick(&view, cx);
    let _ = finish.send(());
    for _ in 0..10 {
        tick(&view, cx);
    }
    view.update_in(cx, |this, window, cx| this.end_settings_modal(window, cx));
    assert_eq!(peer.wait(&view, cx, 2), SENT);
}

/// A host that reads until the first input, then nothing more, and hangs up
/// when it is told to.
fn deaf_peer() -> (Client, mpsc::Receiver<ClientMessage>, mpsc::Sender<()>) {
    let (local, mut server) = Stream::pair().unwrap_or_else(|error| panic!("{error}"));
    let (heard, messages) = mpsc::channel();
    let (hang_up, end) = mpsc::channel();
    let mut talk = move || -> Result<(), Box<dyn std::error::Error>> {
        let _: ClientMessage = read_message(&mut server, MAX_FRAME_SIZE)?;
        let welcome = include_str!("../../../fixtures/endpoint-welcome-v1.json");
        let mut welcome: serde_json::Value = serde_json::from_str(welcome)?;
        welcome["server_version"] = sheprd_client::MIN_HERDR_VERSION.into();
        for (kind, data) in [
            (ENDPOINT_WELCOME_KIND, welcome.to_string()),
            (ENDPOINT_SNAPSHOT_KIND, crate::mock_peer::SNAPSHOT.into()),
        ] {
            let kind = kind.into();
            let message = ServerMessage::EndpointControl { kind, data };
            write_message(&mut server, &message, MAX_FRAME_SIZE)?;
        }
        let mut surface = crate::mock_peer::surface(7);
        write_message(
            &mut server,
            &ServerMessage::PaneSurface(surface.clone()),
            MAX_FRAME_SIZE,
        )?;
        loop {
            match read_message(&mut server, MAX_FRAME_SIZE)? {
                ClientMessage::ClientShellResize { surface_size, .. } => {
                    let (cols, rows) = (surface_size.cols, surface_size.rows);
                    let cell = surface.frame.cells[0].clone();
                    surface.surface_revision += 1;
                    (surface.frame.width, surface.frame.height) = (cols, rows);
                    surface.frame.cells = vec![cell; usize::from(cols) * usize::from(rows)];
                    let message = ServerMessage::PaneSurface(surface.clone());
                    write_message(&mut server, &message, MAX_FRAME_SIZE)?;
                }
                message @ ClientMessage::ClientShellPaneInput { .. } => {
                    heard.send(message)?;
                    let _ = end.recv_timeout(WAIT);
                    return Ok(());
                }
                _ => {}
            }
        }
    };
    std::thread::spawn(move || {
        let _ = talk();
    });
    let client = sheprd_client::connect_with_connector(
        ConnectTarget::Local,
        ConnectOptions::default(),
        true,
        move |_, _| Ok(local),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    (client, messages, hang_up)
}

/// The place of a paste in the connection's queue also goes away when the
/// connection ends with it. That is no sign that the host has the text.
#[gpui::test]
fn a_message_in_a_connection_that_ends_stays_a_draft(cx: &mut TestAppContext) {
    let (client, messages, hang_up) = deaf_peer();
    let (view, cx, _peer) = connected_by(cx, client, mpsc::channel().1);
    cx.simulate_input("x");
    until(&view, cx, |_| messages.try_recv().is_ok());
    open(&view, cx);
    // More than the socket holds while nobody reads.
    type_text(&view, cx, &"long ".repeat(50_000));
    press_return(&view, cx, true);
    tap(cx, "compose-send");
    until(&view, cx, |this| {
        this.compose_phase() == Some(Phase::Pasting)
    });
    for _ in 0..20 {
        tick(&view, cx);
    }
    let _ = hang_up.send(());
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.shell.compose.desk.drafts().len(),
            1,
            "the text is lost"
        );
        assert_eq!(failure(this), Some(SendFailure::MaybeSent));
    });
}
