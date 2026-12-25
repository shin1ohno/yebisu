//! The P13 fixture peer's idle bound starts when it is armed (the first
//! fixture tap), not at connect.
#![allow(clippy::unwrap_used)]
use serde_json::Value;
use sheprd_client::protocol::ClientMessage;
use std::{
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};

fn request(client: &sheprd_client::Client, label: &str) {
    client
        .handle
        .request(
            "boot-v1",
            sheprd_client::Method::PaneScroll,
            serde_json::json!({"pane_id":"w1:p1","offset_from_bottom":100,"p13_settle":label}),
        )
        .unwrap();
}

/// Waits for `label`'s request at the peer; the peer thread is alive.
fn reached(received: &std::sync::mpsc::Receiver<ClientMessage>, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let message = received
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|e| panic!("{label} never reached the peer: {e}"));
        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
            let request: Value = serde_json::from_str(&request).unwrap();
            if request["params"]["p13_settle"] == label {
                return;
            }
        }
    }
}

#[test]
fn fixture_peer_idle_bound_starts_at_the_first_tap() {
    // Half of it is the margin for a late wake-up on a busy machine.
    let limit = Duration::from_secs(1);
    let (client, received, idle) = crate::find::peer::connect_idle(limit).unwrap();
    // Unarmed (no fixture tap yet): three bounds of silence keep the link.
    std::thread::sleep(limit * 3);
    assert!(
        !client.handle.is_disconnected(),
        "link dropped before the first tap"
    );
    request(&client, "before-tap");
    reached(&received, "before-tap");

    // The first tap arms the bound; activity inside it keeps the link.
    idle.arm();
    let armed = Instant::now();
    std::thread::sleep(limit / 2);
    // The peer stamps its last activity when it receives the request, which is
    // after this instant and before `reached` returns; stamping here, not after
    // `reached`, keeps the lower bound below the peer's own clock.
    let sent = Instant::now();
    request(&client, "after-tap");
    reached(&received, "after-tap");
    // A later tap does not restart the bound.
    idle.arm();

    // Silence past the bound ends the link: the peer thread exits, dropping
    // its receipt sender, and the client sees the disconnect.
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match received.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(_) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("armed idle bound never ended the link"),
        }
    }
    let ended = Instant::now();
    assert!(
        ended.duration_since(sent) >= limit,
        "ended inside the bound"
    );
    assert!(ended.duration_since(armed) >= limit + limit / 2);
    while !client.handle.is_disconnected() {
        assert!(
            Instant::now() < deadline,
            "client never saw the dropped link"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
