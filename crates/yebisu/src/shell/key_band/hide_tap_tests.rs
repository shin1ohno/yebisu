//! The software keyboard's basic loop (review 1377443808): Hide puts it away
//! and a tap on the terminal asks for it again.
use super::tests::{
    assert_dismissals, float_keyboard, install, press_row_key, received, record_dismissals,
    set_insets, wait_for_terminal,
};
use crate::{app::Smoke, mock_peer, terminal_controls::keyboard_requests};
use gpui::{TestAppContext, TouchEvent, TouchId, TouchPhase, point, px, size};
use sheprd_client::protocol::ClientPaneInputEvent;
use std::sync::mpsc;

/// With Start: Drag the request comes from the release, with Start: Select
/// from the press.
#[gpui::test]
fn review_1377443808_a_tap_after_hide_brings_the_keyboard_back(cx: &mut TestAppContext) {
    for drag_select in [true, false] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1376.), px(1032.)));
        let (client, replies) =
            mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
        view.update(cx, |app, _| {
            install(app, client);
            app.handoff.drag_select = drag_select;
        });
        wait_for_terminal(&view, cx);
        float_keyboard(&view, cx);
        wait_for_terminal(&view, cx);
        cx.update(|window, cx| {
            view.update(cx, |app, cx| app.terminal_focus.focus(window, cx));
        });
        let (records, recorded) = mpsc::sync_channel(256);
        view.update(cx, |app, _| {
            app.observation = crate::observation::Observation::injected(records);
        });
        let requests = || -> Vec<String> {
            recorded
                .try_iter()
                .filter(|record: &serde_json::Value| record["kind"] == "keyboard-request")
                .map(|record| record["reason"].as_str().unwrap_or_default().to_owned())
                .collect()
        };
        let window = record_dismissals(cx);
        press_row_key(&view, cx, "hide");
        assert_dismissals(cx, &[window]);
        set_insets(&view, cx, 0., false);
        wait_for_terminal(&view, cx);
        assert!(requests().is_empty(), "Hide asked for the keyboard again");
        keyboard_requests::take();

        let g = view.read_with(cx, |app, _| app.terminal.geometry);
        let position = g.grid.origin + point(px(3.5 * g.cell_width), px(2.5 * g.cell_height));
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            cx.simulate_event(TouchEvent {
                id: TouchId(1),
                phase,
                position,
                predicted_position: None,
                force: None,
            });
        }
        cx.run_until_parked();
        assert_eq!(requests(), ["terminal-tap"], "drag_select={drag_select}");
        assert_eq!(keyboard_requests::take(), 1, "only the record was made");
        assert_dismissals(cx, &[window]);

        wait_for_terminal(&view, cx);
        cx.simulate_input("k");
        assert_eq!(
            received(&replies),
            ClientPaneInputEvent::TextCommit("k".into())
        );
    }
}
