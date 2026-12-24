//! Challenges, sessions, and what a restart keeps.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Phone, Rig, device::key};
use serde_json::json;
use std::{collections::HashSet, time::Duration};
use yebisu_bell_core::{
    id::{DeviceId, HostId},
    trust::sign,
};

#[tokio::test]
async fn a_session_needs_the_everyday_key_of_a_paired_device() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let mut phone = rig.phone(1).await;
    let refused = rig.client.send("GET", "/v1/state", None, b"").await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (401, "unauthorized")
    );

    for wrong in [&phone.presence, &phone.seal, &key(9, 1)] {
        let proof = phone.proof(wrong, &[]).await;
        let reply = rig.client.post("/v1/session", &proof).await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (401, "unauthorized")
        );
    }
    phone.sign_in().await;
    assert_eq!(phone.state().await["hosts"][0]["name"], "pro-dev");
    let session = rig
        .client
        .post("/v1/session", &phone.proof(&phone.everyday, &[]).await)
        .await
        .ok();
    let port = rig.server.address().port();
    assert_eq!(
        session["addresses"],
        json!([format!("https://127.0.0.1:{port}")])
    );
}

/// A hub in the middle cannot sign in at another hub as the device.
#[tokio::test]
async fn a_signature_for_another_hub_is_worthless_here() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let mut phone = rig.phone(1).await;
    phone.hub = HostId::from_bytes([8; 32]);
    let proof = phone.proof(&phone.everyday, &[]).await;
    assert_eq!(rig.client.post("/v1/session", &proof).await.status, 401);
}

/// A proof for one purpose must not serve another one.
#[tokio::test]
async fn a_signature_serves_one_purpose() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let elevate = phone.proof(&phone.everyday, &[b"elevate"]).await;
    assert_eq!(rig.client.post("/v1/session", &elevate).await.status, 401);
    let sign_in = phone.proof(&phone.presence, &[]).await;
    let reply = rig
        .client
        .post_as("/v1/elevate", &phone.token, &sign_in)
        .await;
    assert_eq!(reply.status, 401);
}

#[tokio::test]
async fn a_challenge_works_once_and_for_a_minute() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let proof = phone.proof(&phone.everyday, &[]).await;
    rig.client.post("/v1/session", &proof).await.ok();
    assert_eq!(rig.client.post("/v1/session", &proof).await.status, 401);

    // A wrong signature uses it up as well, so nobody can try twice.
    let proof = phone.proof(&phone.everyday, &[]).await;
    let mut wrong = proof.clone();
    wrong["signature"] = json!(sign(&phone.everyday, b"something else"));
    assert_eq!(rig.client.post("/v1/session", &wrong).await.status, 401);
    assert_eq!(rig.client.post("/v1/session", &proof).await.status, 401);

    let proof = phone.proof(&phone.everyday, &[]).await;
    rig.clock.advance(Duration::from_secs(60));
    assert_eq!(rig.client.post("/v1/session", &proof).await.status, 401);
}

#[tokio::test]
async fn nobody_learns_from_a_challenge_who_is_paired() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let shape = |reply: serde_json::Value| -> Vec<(String, usize)> {
        reply
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| (name.clone(), value.to_string().len()))
            .collect()
    };
    let mut nonces = HashSet::new();
    let mut shapes = HashSet::new();
    for device in [phone.device, DeviceId::from_bytes([9; 16])] {
        let who = json!({ "device": device });
        let reply = rig.client.post("/v1/session/challenge", &who).await.ok();
        nonces.insert(reply["nonce"].to_string());
        shapes.insert(shape(reply));
    }
    assert_eq!((nonces.len(), shapes.len()), (2, 1));
}

#[tokio::test]
async fn challenges_are_limited_per_address() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::with(state.path(), yebisu_bell::http::Limits::default()).await;
    rig.clock.stop();
    let who = json!({ "device": DeviceId::from_bytes([9; 16]) });
    for _ in 0..20 {
        rig.client.post("/v1/session/challenge", &who).await.ok();
    }
    let limited = rig.client.post("/v1/session/challenge", &who).await;
    assert_eq!(
        (limited.status, limited.error().as_str()),
        (429, "slow_down")
    );
    assert_eq!(limited.header("retry-after"), Some("3"));
}

#[tokio::test]
async fn a_session_ends_after_twelve_hours() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    rig.clock.advance(Duration::from_secs(12 * 60 * 60 - 60));
    phone.state().await;
    rig.clock.advance(Duration::from_secs(60));
    assert_eq!(rig.client.get("/v1/state", &phone.token).await.status, 401);
}

#[tokio::test]
async fn odd_authorization_headers_are_refused() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let long = "A".repeat(4_000);
    for token in ["", "x", &phone.token[1..], &long, "Bearer"] {
        let reply = rig.client.get("/v1/state", token).await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (401, "unauthorized")
        );
    }
    let mut connection = rig.client.connect().await.unwrap();
    let head = format!(
        "GET /v1/state HTTP/1.1\r\nHost: hub\r\nAuthorization: Basic {}\r\n\r\n",
        phone.token
    );
    connection.write(head.as_bytes()).await.unwrap();
    assert_eq!(connection.reply().await.unwrap().status, 401);
}

/// The devices, the certificate authority and the keys stay; sessions end.
#[tokio::test]
async fn a_restart_keeps_the_devices_and_the_identity() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let old = rig.signed_in(1).await;
    let fingerprint = rig.server.fingerprint();
    let revision = old.state().await["rev"].as_u64().unwrap();
    drop(rig);

    let rig = Rig::start(state.path()).await;
    assert_eq!(rig.server.fingerprint(), fingerprint);
    let mut phone = Phone::new(1, rig.client.clone());
    phone.device = old.device;
    let refused = rig.client.get("/v1/state", &old.token).await;
    assert_eq!(refused.status, 401);
    phone.sign_in().await;
    // The revision of the old run must not look current now.
    let path = format!("/v1/state?since={revision}&wait=25");
    let started = std::time::Instant::now();
    let new = rig.client.get(&path, &phone.token).await.ok();
    assert_ne!(new["rev"].as_u64(), Some(revision));
    assert!(started.elapsed() < Duration::from_secs(5));
    let card = rig.origin.ask(1, "git push").await;
    let press = phone.press(&card, "c2", yebisu_bell_core::trust::Level::Locked, 1);
    assert_eq!(phone.answer(&press).await["result"], "applied");
}
