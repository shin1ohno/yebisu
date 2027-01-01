//! What the hub refuses when a device vouches for another one. It could not make
//! such a signature itself, and the linked hosts check it again.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{
    Phone, Rig,
    device::{key, public},
};
use serde_json::{Value, json};
use std::time::Duration;
use yebisu_bell::http::Limits;
use yebisu_bell_core::id::{DeviceId, HostId};

const PATH: &str = "/v1/endorse";

#[tokio::test]
async fn only_a_presence_key_over_the_stored_keys_vouches() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let (phone, tablet) = (rig.signed_in(1).await, rig.signed_in(2).await);
    let body = |other: &Phone, signature: String| json!({ "device": other.device, "signature": signature });
    let good = body(&tablet, phone.vouches(&tablet));
    let send = |body: Value, token: String| {
        let client = rig.client.clone();
        async move {
            let reply = client.post_as(PATH, &token, &body).await;
            (reply.status, reply.error())
        }
    };
    assert_eq!(rig.client.get("/v1/endorsements", "x").await.status, 401);
    assert_eq!(send(good.clone(), "x".to_owned()).await.0, 401);
    // Nobody is linked, so nobody waits.
    let none = rig.client.get("/v1/endorsements", &phone.token).await.ok();
    assert_eq!(none["devices"], json!([]));

    let third = rig.signed_in(3).await;
    let everyday = Phone {
        presence: third.everyday.clone(),
        token: third.token.clone(),
        device: third.device,
        ..Phone::new(3, rig.client.clone())
    };
    let mut elsewhere = Phone::new(1, rig.client.clone());
    elsewhere.hub = HostId::from_bytes([1; 32]);
    let mut other_seal = Phone::new(2, rig.client.clone());
    other_seal.device = tablet.device;
    other_seal.seal = phone.seal.clone();
    let mut stranger = Phone::new(7, rig.client.clone());
    stranger.device = DeviceId::from_bytes([7; 16]);
    let cases = [
        (
            &everyday,
            body(&tablet, everyday.vouches(&tablet)),
            401,
            "unauthorized",
        ),
        (
            &phone,
            body(&tablet, elsewhere.vouches(&tablet)),
            401,
            "unauthorized",
        ),
        (
            &phone,
            body(&tablet, phone.vouches(&other_seal)),
            401,
            "unauthorized",
        ),
        (
            &phone,
            body(&tablet, tablet.vouches(&tablet)),
            401,
            "unauthorized",
        ),
        (
            &phone,
            body(&tablet, "AAAA".to_owned()),
            401,
            "unauthorized",
        ),
        (&phone, body(&phone, phone.vouches(&phone)), 409, "refused"),
        (
            &phone,
            body(&stranger, phone.vouches(&stranger)),
            404,
            "not_found",
        ),
        (&phone, json!({ "device": tablet.device }), 400, "malformed"),
        (
            &phone,
            json!({ "device": "x", "signature": "x" }),
            400,
            "malformed",
        ),
    ];
    for (who, body, status, word) in cases {
        let said = send(body.clone(), who.token.clone()).await;
        assert_eq!(said, (status, word.to_owned()), "{body}");
    }
    assert!(
        rig.devices
            .list()
            .iter()
            .all(|known| known.endorsements.is_empty())
    );

    // A watch has no such key.
    let mut watch = Phone::new(4, rig.client.clone());
    watch.kind = "watch";
    let enrolling = phone.vouch(&watch).await;
    let enrolled = rig
        .client
        .post_as("/v1/devices/watch", &phone.token, &enrolling)
        .await
        .ok();
    watch.device = serde_json::from_value(enrolled["device"].clone()).unwrap();
    watch.sign_in().await;
    let said = send(body(&tablet, watch.vouches(&tablet)), watch.token.clone()).await;
    assert_eq!(said, (403, "needs_presence".to_owned()));

    // Twice is once, and it is on disk.
    for _ in 0..2 {
        rig.client.post_as(PATH, &phone.token, &good).await.ok();
    }
    let kept = || {
        yebisu_bell::devices::Devices::load(state.path())
            .unwrap()
            .get(&tablet.device)
            .unwrap()
    };
    assert_eq!(kept().endorsements.len(), 1);
    assert_eq!(kept().endorsements[0].by, phone.device);
    // New keys need a new signature, and a revoked device's word is worth nothing.
    rig.client
        .post_as(PATH, &third.token, &body(&tablet, third.vouches(&tablet)))
        .await
        .ok();
    assert_eq!(kept().endorsements.len(), 2);
    rig.server.revoke(&third.device).await.unwrap();
    assert_eq!(
        rig.devices.get(&tablet.device).unwrap().endorsements.len(),
        1
    );
    let mut again = tablet;
    again.seal = key(9, 3);
    again.pair(&rig.server).await;
    assert!(
        rig.devices
            .get(&again.device)
            .unwrap()
            .endorsements
            .is_empty()
    );
}

/// An open app asks every half minute who waits. That is no try of a stranger: all
/// that its address may still try is there for the others behind the same router.
#[tokio::test]
async fn asking_who_waits_uses_up_nothing() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), Limits::default()).await;
    let phone = rig.signed_in(1).await;
    rig.clock.stop();
    // What pairing has used is there again.
    rig.clock.advance(Duration::from_secs(600));
    let lines = rig.record.lines().len();
    for _ in 0..300 {
        let reply = rig.client.get("/v1/endorsements", &phone.token).await.ok();
        assert_eq!(reply["devices"], json!([]));
    }
    assert_eq!(rig.record.lines().len(), lines);
    let who = json!({ "device": phone.device }).to_string();
    let forged = Phone::new(7, rig.client.clone()).receipts("[]");
    for (path, body, allowed) in [
        ("/v1/session/challenge", who, 20),
        ("/v1/receipts", forged, 30),
    ] {
        for number in 0..=allowed {
            let reply = rig.client.send("POST", path, None, body.as_bytes()).await;
            let is_limited = reply.status == 429;
            assert_eq!(is_limited, number == allowed, "{path} {number}");
        }
    }
}

/// A phone without the second key could never allow what needs presence, nor
/// vouch for the next device, and the owner would not learn why.
#[tokio::test]
async fn only_a_watch_may_lack_the_presence_key() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = Phone::new(1, rig.client.clone());
    for (kind, status) in [("phone", 400), ("tablet", 400), ("watch", 200)] {
        let code = rig.server.start_pairing(None).unwrap();
        let (token, _) = http_support::device::link(&code.link);
        let mut body = phone.claim_body(&token);
        body["kind"] = json!(kind);
        body["keys"] = json!({ "everyday": public(&phone.everyday) });
        let reply = rig.client.post("/v1/pair/claim", &body).await;
        assert_eq!(reply.status, status, "{kind}");
        if status == 400 {
            assert_eq!(reply.error(), "malformed");
            // The code is not used up by it.
            let good = phone.claim_body(&token);
            rig.client.post("/v1/pair/claim", &good).await.ok();
        }
        rig.server.deny();
    }
    assert!(rig.devices.list().is_empty());
}
