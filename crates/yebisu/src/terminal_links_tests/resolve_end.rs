//! Herdr's own link rule takes Japanese text after an address into it, so
//! its answer for a wrapped address is cut as an address on one row is.
use super::{
    tap::{command, press, settle_open, target},
    touch::connected_held,
};
use crate::terminal_links::{qa, resolve::receive};
use gpui::TestAppContext;
use serde_json::json;
use sheprd_client::protocol::ClientMessage;
use std::{sync::Arc, time::Duration};

#[gpui::test]
fn issue_1480_herdrs_answer_for_a_wrapped_address_ends_before_japanese(cx: &mut TestAppContext) {
    let (view, cx, wire, _answers) = connected_held(cx);
    let rest = qa::WRAPPED.len() - qa::WRAPPED_TOP.len();
    let width = view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let width = usize::from(surface.frame.width);
        let after = &mut surface.frame.cells[14 * width + rest..][..6];
        for (cell, symbol) in after.iter_mut().zip(["を", " ", "参", " ", "照", " "]) {
            cell.symbol = symbol.into();
        }
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
        width
    });
    let at = target(&view, cx, "wrapped");
    press(cx, at, command());
    let id = loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("no request: {e}"));
        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
            let request: serde_json::Value =
                serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
            if request["method"] == "pane.link.resolve" {
                break request["id"].as_str().unwrap_or_default().to_owned();
            }
        }
    };
    let answer = json!({"id": id, "result": {"type": "pane_link_resolved", "regions": [
        {"row": 13, "start_col": width - qa::WRAPPED_TOP.len(), "end_col": width - 1},
        {"row": 14, "start_col": 0, "end_col": rest + 5},
    ]}});
    view.update(cx, |this, _| {
        let Ok(mut live) = this.terminal.link.inbox.lock() else {
            panic!("inbox");
        };
        receive(&mut live, &id, &answer);
    });
    settle_open(&view, cx, 5);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::WRAPPED));
}
