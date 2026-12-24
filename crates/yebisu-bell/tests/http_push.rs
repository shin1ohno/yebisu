//! Push registration, and what the devices report about the pushes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Reply, Rig, device::public};
use serde_json::json;
use std::sync::atomic::Ordering;
use yebisu_bell::devices::{Devices, PushEnvironment};
use yebisu_bell_core::{
    id::{PushId, QuestionId},
    record::{Event, Seen},
};

async fn register(rig: &Rig, token: &str, body: &serde_json::Value) -> Reply {
    rig.client
        .send("PUT", "/v1/push", Some(token), body.to_string().as_bytes())
        .await
}

#[tokio::test]
async fn a_device_registers_its_tokens_and_they_survive_a_restart() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let mut targets = rig.devices.push_devices();
    assert!(targets.borrow_and_update().is_empty());
    let alert = "AB".repeat(32);
    let body = json!({ "environment": "production", "alert": alert });
    register(&rig, &phone.token, &body).await.ok();
    assert!(targets.has_changed().unwrap());
    let target = targets.borrow_and_update()[0].clone();
    assert_eq!(target.device, phone.device);
    assert_eq!(target.seal, public(&phone.seal));
    assert_eq!(target.push.tokens.environment, PushEnvironment::Production);
    assert_eq!(
        target.push.tokens.alert.as_ref().unwrap().as_str(),
        alert.to_lowercase()
    );
    assert_eq!(
        Devices::load(state.path()).unwrap().push_devices().borrow()[0],
        target
    );

    rig.devices
        .drop_push_token(&phone.device, target.push.tokens.alert.as_ref().unwrap());
    assert!(targets.borrow_and_update().is_empty());
    register(&rig, &phone.token, &body).await.ok();
    assert_eq!(targets.borrow_and_update().len(), 1);
    rig.server.revoke(&phone.device).await.unwrap();
    assert!(targets.borrow_and_update().is_empty());
}

/// The app was installed again and paired as a new device, but Apple gave it
/// the same token. It must get each notice once.
#[tokio::test]
async fn a_token_belongs_to_the_device_that_registered_it_last() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let (old, new) = (rig.signed_in(1).await, rig.signed_in(2).await);
    let token = "0a".repeat(32);
    let body =
        json!({ "environment": "production", "alert": token, "activity_start": "0b".repeat(40) });
    register(&rig, &old.token, &body).await.ok();
    let body = json!({ "environment": "production", "alert": token });
    register(&rig, &new.token, &body).await.ok();
    let targets = rig.devices.push_devices().borrow().clone();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].device, new.device);
    let left = rig.devices.get(&old.device).unwrap().push.unwrap().tokens;
    assert!(left.alert.is_none() && left.activity_start.is_some());
}

#[tokio::test]
async fn odd_registrations_are_refused() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let good = "0a".repeat(32);
    for body in [
        json!({ "alert": good }),
        json!({ "environment": "sandbox", "alert": good }),
        json!({ "environment": "production", "alert": "../../3/device/x" }),
        json!({ "environment": "production", "alert": "0a" }),
        json!({ "environment": "production", "alert": "0a".repeat(300) }),
        json!({ "environment": "production", "alert": 5 }),
    ] {
        let reply = register(&rig, &phone.token, &body).await;
        assert_eq!((reply.status, reply.error().as_str()), (400, "malformed"));
    }
    let body = json!({ "environment": "production", "alert": good });
    let reply = register(&rig, "nothing", &body).await;
    assert_eq!(reply.status, 401);
    assert!(rig.devices.push_devices().borrow().is_empty());
}

fn receipt(push: u8, event: &str) -> serde_json::Value {
    json!({
        "push": PushId::from_bytes([push; 16]), "question": QuestionId::from_bytes([1; 16]),
        "event": event, "at_ms": 1_050, "opened": true, "surface": "phone",
    })
}

#[tokio::test]
async fn receipts_are_written_once_with_the_clock_offset() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    // Spaces and field order are the device's business: the bytes are signed.
    let receipts = format!("[ {} ,{} ]", receipt(1, "received"), receipt(1, "shown"));
    let batch = phone.receipts(&receipts);
    let post = |batch: String| async {
        let batch = batch;
        rig.client
            .send("POST", "/v1/receipts", None, batch.as_bytes())
            .await
    };
    let reply = post(batch.clone()).await.ok();
    assert_eq!(reply["accepted"], 2);
    let written = |rig: &Rig| -> Vec<Event> {
        rig.record
            .lines()
            .into_iter()
            .filter(|line| matches!(line, Event::Receipt { .. }))
            .collect()
    };
    let lines = written(&rig);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0],
        Event::Receipt {
            push: PushId::from_bytes([1; 16]),
            question: Some(QuestionId::from_bytes([1; 16])),
            device: phone.device,
            seen: Seen::Received,
            device_ms: 1_050,
            // The hub said 5100 when the device's clock showed 1000 + 200 / 2.
            offset_ms: 4_000,
            error_ms: 100,
            opened: true,
            surface: "phone".to_owned(),
        }
    );
    // The acknowledgement was lost and more has happened since.
    let more = format!("[{},{}]", receipt(1, "received"), receipt(2, "received"));
    assert_eq!(post(phone.receipts(&more)).await.ok()["accepted"], 2);
    assert_eq!(post(batch).await.ok()["accepted"], 2);
    assert_eq!(written(&rig).len(), 3);
    // Another device may report the same push identifier for itself.
    let tablet = rig.phone(2).await;
    post(tablet.receipts(&more)).await.ok();
    assert_eq!(written(&rig).len(), 5);
}

#[tokio::test]
async fn receipts_that_could_not_be_written_are_not_acknowledged() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let batch = phone.receipts(&format!("[{}]", receipt(1, "received")));
    rig.record.full.store(true, Ordering::SeqCst);
    let send = || {
        rig.client
            .send("POST", "/v1/receipts", None, batch.as_bytes())
    };
    assert_eq!(send().await.status, 503);
    rig.record.full.store(false, Ordering::SeqCst);
    send().await.ok();
    assert!(matches!(rig.record.lines()[1], Event::Receipt { .. }));
}

#[tokio::test]
async fn receipts_need_the_devices_signature_over_the_bytes_sent() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let batch = phone.receipts(&format!("[{}]", receipt(1, "received")));
    let changed = batch.replace("\"opened\":true", "\"opened\":false");
    assert_ne!(batch, changed);
    let spaced = batch.replace("\"opened\":true", "\"opened\": true");
    for body in [changed, spaced] {
        let reply = rig
            .client
            .send("POST", "/v1/receipts", None, body.as_bytes())
            .await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (401, "unauthorized")
        );
    }
    let many = vec![receipt(1, "received").to_string(); 257].join(",");
    let odd = receipt(1, "received")
        .to_string()
        .replace("phone", "Phone 1");
    let unknown = receipt(1, "eaten").to_string();
    for receipts in [
        format!("[{many}]"),
        format!("[{odd}]"),
        format!("[{unknown}]"),
        "{}".into(),
    ] {
        let batch = phone.receipts(&receipts);
        let reply = rig
            .client
            .send("POST", "/v1/receipts", None, batch.as_bytes())
            .await;
        assert_eq!((reply.status, reply.error().as_str()), (400, "malformed"));
    }
    // A clock comparison that no clock can have made.
    let batch = phone
        .receipts(&format!("[{}]", receipt(1, "received")))
        .replace("\"sent_ms\":1000", "\"sent_ms\":18446744073709551615");
    let reply = rig
        .client
        .send("POST", "/v1/receipts", None, batch.as_bytes())
        .await;
    assert_eq!(reply.status, 400);
    assert_eq!(rig.record.lines().len(), 1, "only the pairing");
}
