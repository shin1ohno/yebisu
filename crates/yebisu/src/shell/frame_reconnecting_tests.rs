//! A2: a Herdr 1 view dialed again after Background under the frame it
//! kept reads Connecting, with no Reconnect offer, until its dial ends
//! (`chrome_state`). Without a kept frame the return reads as before.
use crate::{app::Smoke, live::Live, mock_peer};
use gpui::{AppContext, AppLifecyclePhase, TestAppContext};
use sheprd_client::ClientEvent;
use std::sync::Arc;

const HOST: &str = "frame-reconnect@invalid.test";

fn shown() -> Live {
    let mut live = Live::default();
    live.connected = true;
    live.apply(ClientEvent::Snapshot(Arc::new(
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture {e}")),
    )));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
    live
}

/// Leaves with no grace and comes back: the chrome state the return shows
/// while its dial runs.
fn returned(cx: &mut TestAppContext, frame: bool) -> crate::shell::ChromeState {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.terminal.open = true;
        if frame {
            this.terminal.live = shown();
        }
        this.lifecycle(AppLifecyclePhase::Background, cx);
        assert_eq!(this.terminal.retains_frame(), frame);
        assert!(!this.chrome_state().connecting, "connecting while away");
        this.lifecycle(AppLifecyclePhase::Active, cx);
        // The empty state's card never lies over a kept frame.
        assert_eq!(this.terminal_empty_state().is_none(), frame);
        this.chrome_state()
    })
}

#[gpui::test]
fn a2_a_return_under_the_kept_frame_reads_connecting(cx: &mut TestAppContext) {
    let state = returned(cx, true);
    assert!(!state.connected);
    assert!(state.connecting, "the return under the kept frame");
    assert!(!state.offers_reconnect());
}

#[gpui::test]
fn a2_a_return_without_a_kept_frame_reads_as_before(cx: &mut TestAppContext) {
    let state = returned(cx, false);
    assert!(!state.connecting);
    assert!(state.offers_reconnect());
}
