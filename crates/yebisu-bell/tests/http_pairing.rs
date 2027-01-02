//! Pairing at the hub: the code works once and for a minute, the digits are
//! those of the device in the owner's hand, and nothing else gets in.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use http_support::{
    Phone, Rig,
    client::Client,
    device::{link, public},
    eventually,
};
use serde_json::json;
use std::{sync::atomic::Ordering, time::Duration};
use yebisu_bell::{auth::Stage, devices::DeviceKind};
use yebisu_bell_core::{framed::Framed, record::Event};

#[tokio::test]
async fn a_phone_is_paired_after_its_digits_are_confirmed() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());

    let code = rig.server.start_pairing(None).unwrap();
    let (token, fingerprint) = link(&code.link);
    let port = rig.server.address().port();
    assert_eq!(code.address, format!("https://127.0.0.1:{port}"));
    assert!(code.link.starts_with(&code.address));
    let expected: String = rig
        .server
        .fingerprint()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(fingerprint, expected);
    assert!(code.qr.lines().count() > 20, "{}", code.qr);
    assert_eq!(*rig.server.pairing().borrow(), Stage::Open);

    let claim = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&token))
        .await
        .ok();
    let digits = claim["code"].as_str().unwrap();
    let path = format!("/v1/pair/claim/{}", claim["claim"].as_str().unwrap());
    let waiting = rig.client.send("GET", &path, None, b"").await.ok();
    assert_eq!(waiting, json!({ "v": 1, "state": "waiting" }));
    assert_eq!(
        *rig.server.pairing().borrow(),
        Stage::Claimed {
            name: "iPhone 1".to_owned(),
            kind: DeviceKind::Phone,
            code: digits.to_owned(),
        }
    );
    // The device can compute the digits itself from what it knows.
    let nonce = URL_SAFE_NO_PAD
        .decode(claim["nonce"].as_str().unwrap())
        .unwrap();
    let hash = Framed::new("yebisu-bell-pair-v1")
        .bytes(&URL_SAFE_NO_PAD.decode(&token).unwrap())
        .bytes(&public(&phone.everyday).point())
        .bytes(&public(&phone.presence).point())
        .bytes(&public(&phone.seal).point())
        .bytes(&nonce)
        .sha256();
    let value = u32::from_be_bytes(hash[..4].try_into().unwrap()) % 1_000_000;
    assert_eq!(digits, format!("{value:06}"));

    let device = rig.server.approve(digits).await.unwrap();
    let approved = rig.client.send("GET", &path, None, b"").await.ok();
    assert_eq!(
        approved,
        json!({
            "v": 1,
            "state": "approved",
            "device": device,
            "hub": http_support::HOST,
            "addresses": [format!("https://127.0.0.1:{port}")],
            "hosts": [{ "host": http_support::HOST, "name": "pro-dev" }],
        })
    );
    assert_eq!(*rig.server.pairing().borrow(), Stage::Approved(device));
    let stored = rig.devices.get(&device).unwrap();
    assert_eq!(
        (stored.name.as_str(), stored.kind),
        ("iPhone 1", DeviceKind::Phone)
    );
    assert_eq!(
        rig.record.lines(),
        [Event::DevicePaired {
            device,
            kind: "phone".to_owned(),
            by: None
        }]
    );
    // The confirmed code is worth nothing any more.
    let late = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&token))
        .await;
    assert_eq!((late.status, late.error().as_str()), (409, "pairing_used"));
}

/// Somebody else has seen the code. Nobody can tell who was first, so nobody
/// gets in.
#[tokio::test]
async fn a_second_claim_denies_both() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let code = rig.server.start_pairing(None).unwrap();
    let (token, _) = link(&code.link);
    let (thief, owner) = (
        Phone::new(1, rig.client.clone()),
        Phone::new(2, rig.client.clone()),
    );
    let first = rig
        .client
        .post("/v1/pair/claim", &thief.claim_body(&token))
        .await
        .ok();
    let second = rig
        .client
        .post("/v1/pair/claim", &owner.claim_body(&token))
        .await;
    assert_eq!(
        (second.status, second.error().as_str()),
        (409, "pairing_used")
    );
    assert_eq!(*rig.server.pairing().borrow(), Stage::Denied);
    let digits = first["code"].as_str().unwrap();
    assert!(rig.server.approve(digits).await.is_err());
    let path = format!("/v1/pair/claim/{}", first["claim"].as_str().unwrap());
    let ended = rig.client.send("GET", &path, None, b"").await.ok();
    assert_eq!(ended["state"], "denied");
    assert!(rig.devices.list().is_empty());
}

#[tokio::test]
async fn a_code_lives_for_a_minute() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    let code = rig.server.start_pairing(None).unwrap();
    let (token, _) = link(&code.link);
    rig.clock.advance(Duration::from_secs(60));
    let late = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&token))
        .await;
    assert_eq!(
        (late.status, late.error().as_str()),
        (410, "pairing_expired")
    );
    let stage = rig.server.pairing();
    eventually("the hub shows the end", || {
        *stage.borrow() == Stage::Expired
    })
    .await;
}

/// The person did not answer: the device is told, and a late yes does nothing.
#[tokio::test]
async fn a_claim_waits_two_minutes_for_the_person() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    let code = rig.server.start_pairing(None).unwrap();
    let claim = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&link(&code.link).0))
        .await
        .ok();
    rig.clock.advance(Duration::from_secs(120));
    let digits = claim["code"].as_str().unwrap();
    assert!(rig.server.approve(digits).await.is_err());
    let path = format!("/v1/pair/claim/{}", claim["claim"].as_str().unwrap());
    let ended = rig.client.send("GET", &path, None, b"").await.ok();
    assert_eq!(ended["state"], "expired");
    assert!(rig.devices.list().is_empty());
}

#[tokio::test]
async fn a_new_code_voids_the_old_one_and_deny_ends_a_claim() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    let old = rig.server.start_pairing(None).unwrap();
    let new = rig.server.start_pairing(None).unwrap();
    let refused = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&link(&old.link).0))
        .await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (403, "pairing_invalid")
    );
    let claim = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&link(&new.link).0))
        .await
        .ok();
    rig.server.deny();
    assert!(
        rig.server
            .approve(claim["code"].as_str().unwrap())
            .await
            .is_err()
    );
    assert!(rig.devices.list().is_empty());
}

#[tokio::test]
async fn other_digits_deny_the_pairing() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    let code = rig.server.start_pairing(None).unwrap();
    let claim = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&link(&code.link).0))
        .await
        .ok();
    let right = claim["code"].as_str().unwrap();
    let wrong = if right == "123456" {
        "654321"
    } else {
        "123456"
    };
    assert!(rig.server.approve(wrong).await.is_err());
    assert!(rig.server.approve(right).await.is_err(), "no second guess");
    assert!(rig.devices.list().is_empty());
    assert!(rig.record.lines().is_empty());
}

#[tokio::test]
async fn claims_that_break_the_contract_are_refused_and_leave_the_code_usable() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    let code = rig.server.start_pairing(None).unwrap();
    let good = phone.claim_body(&link(&code.link).0);
    let with = |field: &str, value: serde_json::Value| {
        let mut body = good.clone();
        body[field] = value;
        body
    };
    let everyday = json!(public(&phone.everyday));
    for (what, body) in [
        ("a blank name", with("name", json!(" \n\t "))),
        ("unknown kind", with("kind", json!("television"))),
        ("not a key", with("seal", json!("AAAA"))),
        (
            "sealing with the signing key",
            with("seal", everyday.clone()),
        ),
        (
            "one key for both levels",
            with(
                "keys",
                json!({ "everyday": everyday, "presence": everyday }),
            ),
        ),
        ("a watch with a presence key", with("kind", json!("watch"))),
        ("a missing field", json!({ "token": good["token"] })),
        ("a list", json!([good])),
    ] {
        let reply = rig.client.post("/v1/pair/claim", &body).await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (400, "malformed"),
            "{what}"
        );
    }
    rig.client.post("/v1/pair/claim", &good).await.ok();
}

#[tokio::test]
async fn guessing_a_code_is_slowed_down() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), yebisu_bell::http::Limits::default()).await;
    rig.clock.stop();
    let phone = Phone::new(1, rig.client.clone());
    rig.server.start_pairing(None).unwrap();
    let guess = phone.claim_body(&URL_SAFE_NO_PAD.encode([9; 32]));
    for _ in 0..5 {
        let reply = rig.client.post("/v1/pair/claim", &guess).await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (403, "pairing_invalid")
        );
    }
    let limited = rig.client.post("/v1/pair/claim", &guess).await;
    assert_eq!(
        (limited.status, limited.error().as_str()),
        (429, "slow_down")
    );
    assert_eq!(limited.header("retry-after"), Some("12"));
    rig.clock.advance(Duration::from_secs(12));
    let again = rig.client.post("/v1/pair/claim", &guess).await;
    assert_eq!(again.status, 403);
}

/// The reply to an approved claim names the hub's addresses and every host, and
/// it asks for no session.
#[tokio::test]
async fn an_old_claim_tells_a_removed_device_nothing() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let mut ends = Vec::new();
    for seed in [1, 2] {
        let phone = Phone::new(seed, rig.client.clone());
        let code = rig.server.start_pairing(None).unwrap();
        let body = phone.claim_body(&link(&code.link).0);
        let claim = rig.client.post("/v1/pair/claim", &body).await.ok();
        let digits = claim["code"].as_str().unwrap();
        let device = rig.server.approve(digits).await.unwrap();
        let path = format!("/v1/pair/claim/{}", claim["claim"].as_str().unwrap());
        let told = rig.client.send("GET", &path, None, b"").await.ok();
        assert_eq!(told["state"], "approved");
        ends.push((device, path));
    }
    rig.server.revoke(&ends[0].0).await.unwrap();
    let told = rig.client.send("GET", &ends[0].1, None, b"").await.ok();
    assert_eq!(told, json!({ "v": 1, "state": "denied" }));
    // Nor does one that is good work for ever.
    rig.clock.advance(Duration::from_secs(5 * 60));
    let told = rig.client.send("GET", &ends[1].1, None, b"").await;
    assert_ne!(told.status, 200);
}

#[tokio::test]
async fn an_unknown_claim_says_nothing() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    for claim in [
        URL_SAFE_NO_PAD.encode([9; 16]),
        "x".to_owned(),
        "%ff".to_owned(),
    ] {
        let path = format!("/v1/pair/claim/{claim}");
        let reply = rig.client.send("GET", &path, None, b"").await;
        assert!(matches!(reply.status, 400 | 404), "{claim}");
        reply.error();
    }
}

/// What is not written down did not happen: the device is not paired.
#[tokio::test]
async fn a_device_that_cannot_be_recorded_is_not_paired() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    let code = rig.server.start_pairing(None).unwrap();
    let claim = rig
        .client
        .post("/v1/pair/claim", &phone.claim_body(&link(&code.link).0))
        .await
        .ok();
    rig.record.full.store(true, Ordering::SeqCst);
    let digits = claim["code"].as_str().unwrap();
    assert!(rig.server.approve(digits).await.is_err());
    assert_eq!(*rig.server.pairing().borrow(), Stage::Denied);
    assert!(rig.devices.list().is_empty());
    let reloaded = yebisu_bell::devices::Devices::load(state.path()).unwrap();
    assert!(reloaded.list().is_empty());
}

#[tokio::test]
async fn the_same_phone_pairing_again_stays_one_device() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let first = rig.phone(1).await;
    let second = rig.phone(1).await;
    assert_eq!(first.device, second.device);
    assert_eq!(rig.devices.list().len(), 1);
}

/// A server that is not the one of the pairing code gets nothing: the client
/// stops before it sends a request.
#[tokio::test]
async fn a_client_with_another_fingerprint_does_not_talk() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let mut other = rig.server.fingerprint();
    other[0] ^= 1;
    let client = Client::new(rig.server.address(), other);
    assert!(client.connect().await.is_err());
}
