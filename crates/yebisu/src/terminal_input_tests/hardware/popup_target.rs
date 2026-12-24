//! #781: a terminal shown over the panes has the keyboard, with no tap.
use super::*;
use window::{commit, herdr1, keystroke, press};

fn with_popup(live: &mut Live, id: Option<&str>) {
    let mut surface = live
        .surface
        .as_deref()
        .cloned()
        .unwrap_or_else(|| panic!("surface"));
    surface.popup = id.map(|id| {
        Box::new(ClientShellPopupSurface {
            terminal_id: id.into(),
            title: "note".into(),
            width: None,
            height: None,
            frame: surface.frame.clone(),
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            pixel_width: 0,
            pixel_height: 0,
        })
    });
    // As the reader publishes it: a newer surface, a new input epoch. Far
    // ahead, so no frame the mock peer still sends replaces it.
    surface.surface_revision += 1 << 32;
    live.apply(ClientEvent::Surface(Arc::new(surface)));
}

fn target(input: &mut TerminalInput, text: &str) -> InputTarget {
    input
        .commit(text)
        .unwrap_or_else(|| panic!("{text} was not accepted"))
        .destination
        .target
}

#[test]
fn issue_781_typing_goes_to_the_popup_until_it_closes() {
    let mut live = live();
    let mut input = TerminalInput::default();
    input.sync(&live, 1, None);
    with_popup(&mut live, Some("popup-1"));
    input.sync(&live, 1, None);
    let popup = InputTarget::Popup("popup-1".into());
    assert_eq!(target(&mut input, "y"), popup);
    // The palette opened over the popup and closed again.
    input.detach();
    input.sync(&live, 1, None);
    assert_eq!(target(&mut input, "z"), popup);
    with_popup(&mut live, None);
    input.sync(&live, 1, None);
    assert_eq!(target(&mut input, "q"), InputTarget::Pane("w1:p1".into()));
}

#[gpui::test]
fn issue_781_the_host_receives_keys_for_the_popup(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    for popup in [Some("popup-1"), None] {
        view.update(cx, |this, cx| {
            let inbox = this.terminal.link.inbox.clone();
            let mut live = inbox.lock().unwrap_or_else(|e| e.into_inner());
            with_popup(&mut live, popup);
            drop(live);
            this.poll_terminal(cx);
            this.terminal.size = None;
        });
        commit(&view, cx, "y");
        press(&view, cx, keystroke("enter", None), false);
        view.update(cx, |this, _| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.flush_terminal();
        });
        let mut received = Vec::new();
        while received.len() < 2 {
            let message = receipts
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap_or_else(|e| panic!("wire: {e}, {received:?}"));
            let (to, events) = match message {
                ClientMessage::ClientShellPopupInput {
                    terminal_id,
                    events,
                } => (Some(terminal_id), events),
                ClientMessage::ClientShellPaneInput { events, .. } => (None, events),
                _ => continue,
            };
            received.extend(events.into_iter().map(|event| (to.clone(), event)));
        }
        let to = popup.map(str::to_owned);
        assert_eq!(
            received,
            [
                (to.clone(), window::text("y")),
                (
                    to,
                    expected_key(ClientKeyCode::Enter, 0, ClientKeyKind::Press, false)
                ),
            ]
        );
    }
}
