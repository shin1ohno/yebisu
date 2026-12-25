//! ⌘W and ⇧⌘W with Settings over a connected terminal.
use crate::{app::Smoke, mock_peer};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::time::{Duration, Instant};

fn open_settings(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    cx.run_until_parked();
    assert!(view.read_with(cx, |this, _| this.settings_modal));
}

/// Leaves the peer nothing it could still be about to hear, then types `text`.
fn typed(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update(cx, |this, _| {
        this.terminal.size = None;
        this.refresh_terminal_input();
        this.terminal.input.fresh_gesture();
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            use gpui::EntityInputHandler as _;
            this.replace_text_in_range(None, text, window, cx);
            this.flush_terminal();
        });
    });
}

#[gpui::test]
fn issue_2048_command_w_closes_settings_and_not_the_tab_behind(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "surface timeout");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.terminal_focus.focus(window, cx);
        });
    });
    cx.run_until_parked();

    for chord in ["cmd-w", "cmd-shift-w"] {
        open_settings(&view, cx);
        cx.simulate_keystrokes("w ctrl-w alt-cmd-w x");
        assert!(
            view.read_with(cx, |this, _| this.settings_modal),
            "only {chord} closes the sheet"
        );
        cx.simulate_keystrokes(chord);
        cx.update(|window, cx| {
            let this = view.read(cx);
            assert!(!this.settings_modal, "{chord} left Settings open");
            assert!(this.terminal_focus.is_focused(window), "{chord}");
            assert!(this.shell.panes.close.is_none(), "{chord}");
        });
    }
    typed(&view, cx, "x");
    typed(&view, cx, "end");

    let mut text = Vec::new();
    loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire {e}"));
        match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                assert!(!request.contains(".close"), "closed behind: {request}");
            }
            ClientMessage::ClientShellPaneInput { events, .. } => {
                text.extend(events);
                if text.last() == Some(&ClientPaneInputEvent::TextCommit("end".into())) {
                    break;
                }
            }
            _ => {}
        }
    }
    let expected = ["x", "end"].map(|text| ClientPaneInputEvent::TextCommit(text.into()));
    assert_eq!(text, expected);
}
