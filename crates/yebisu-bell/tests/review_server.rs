//! Written by the independent review of the phone-facing server: defects it
//! found, which are repaired, and cases that no other test covers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{
    Origin, Phone, Rig,
    device::{link, request},
    eventually, roomy,
};
use serde_json::json;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use yebisu_bell::http::Limits;
use yebisu_bell_core::{
    desk::Outcome,
    id::HostId,
    record::Event,
    trust::{DeviceKeys, Level},
};

const SATELLITE: HostId = HostId::from_bytes([8; 32]);

/// Three machines in the owner's network open connections and say nothing.
/// The cap per address leaves room for them to take every place there is.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn silent_strangers_leave_a_place_for_the_owner() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), Limits::default()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let mut held = Vec::new();
    for last in 2..=4u8 {
        for _ in 0..96 {
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            socket.bind(([127, 0, 0, last], 0).into()).unwrap();
            held.push(socket.connect(rig.server.address()).await.unwrap());
        }
    }
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    let body = serde_json::to_vec(&answer).unwrap();
    let mut connection = rig
        .client
        .connect()
        .await
        .expect("the owner's phone gets a connection");
    let reply = connection.request("POST", "/v1/answer", None, &body).await;
    assert_eq!(reply.ok()["result"], "applied");
}

/// The person was told that the host cannot be reached, and may have changed
/// their mind since. A copy of that press that arrives later, for example one
/// the watch gave its phone to carry, must get the same result.
#[tokio::test]
async fn a_refused_press_stays_refused() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let satellite = Origin::attach(&rig.hub, SATELLITE, "studio", rig.devices.roster()).await;
    let card = satellite.ask(3, "git push --force").await;
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    eventually("the question is shown", || {
        rig.hub.question(&card.question).is_ok()
    })
    .await;
    drop(satellite);
    eventually("the link is down", || {
        !rig.hub.state().borrow().hosts[1].reachable
    })
    .await;
    assert_eq!(phone.answer(&press).await["result"], "host_unreachable");

    // The link is back; the question is still open there.
    let satellite = Origin::attach(&rig.hub, SATELLITE, "studio", rig.devices.roster()).await;
    satellite.ask(3, "git push --force").await;
    eventually("the question is open again", || {
        rig.hub.question(&card.question).is_ok()
    })
    .await;
    assert_eq!(phone.answer(&press).await["result"], "host_unreachable");
    assert!(satellite.seen.lock().unwrap().committed.is_empty());
}

/// One press, sent again because replies got lost, is one received answer. The
/// origin keeps this rule in its own lines so that a copied envelope cannot
/// fill the disk.
#[tokio::test]
async fn copies_of_one_press_are_one_line() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    for _ in 0..50 {
        assert_eq!(phone.answer(&press).await["result"], "applied");
    }
    let received = |line: &&Event| matches!(line, Event::AnswerReceived { .. });
    assert_eq!(rig.record.lines().iter().filter(received).count(), 1);
}

/// The phone scans a new code while the disk is full. Refusing that is right,
/// but the pairing it already had was recorded and must stay.
#[tokio::test]
async fn a_failed_second_pairing_keeps_the_first() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let mut watch = Phone::new(3, rig.client.clone());
    watch.kind = "watch";
    let body = phone.vouch(&watch).await;
    rig.client
        .post_as("/v1/devices/watch", &phone.token, &body)
        .await
        .ok();
    assert_eq!(rig.devices.list().len(), 2);

    rig.record.full.store(true, Ordering::SeqCst);
    let code = rig.server.start_pairing(None).unwrap();
    let claim = phone.claim_body(&link(&code.link).0);
    let claim = rig.client.post("/v1/pair/claim", &claim).await.ok();
    let digits = claim["code"].as_str().unwrap();
    assert!(rig.server.approve(digits).await.is_err());
    rig.record.full.store(false, Ordering::SeqCst);

    assert_eq!(rig.devices.list().len(), 2, "the phone and its watch");
    phone.state().await;
}

/// Nothing was typed, because the host was away. Sent again, the same keys must
/// not be called repeated: the app would believe that they arrived.
#[tokio::test]
async fn keys_that_reached_nobody_can_be_sent_again() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    phone.elevate().await.ok();
    let satellite = Origin::attach(&rig.hub, SATELLITE, "studio", rig.devices.roster()).await;
    eventually("it is linked", || rig.hub.state().borrow().hosts.len() == 2).await;
    drop(satellite);
    eventually("the link is down", || {
        !rig.hub.state().borrow().hosts[1].reachable
    })
    .await;
    let path = format!("/v1/agents/a1/input?host={SATELLITE}");
    let keys = json!({ "keys": ["enter"], "request": request(1) });
    let refused = rig.client.post_as(&path, &phone.token, &keys).await;
    assert_eq!(refused.error(), "host_unreachable");

    let satellite = Origin::attach(&rig.hub, SATELLITE, "studio", rig.devices.roster()).await;
    eventually("the link is back", || {
        rig.hub.state().borrow().hosts[1].reachable
    })
    .await;
    let reply = rig.client.post_as(&path, &phone.token, &keys).await;
    assert_eq!(reply.status, 200, "{}", reply.error());
    assert_eq!(satellite.seen.lock().unwrap().typed.len(), 1);
}

/// The question the owner's phone has just rung for is the newest one.
#[tokio::test]
async fn a_cut_state_has_the_newest_question() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let body = "echo 今日は良い天気です; ".repeat(28);
    for number in 0..60 {
        rig.origin.ask(number, &body).await;
    }
    let newest = rig.origin.ask(60, "git push").await;
    eventually("all are there", || {
        rig.hub.state().borrow().cards.len() == 61
    })
    .await;
    let cut = phone.state().await;
    assert_eq!(cut["cut"], true);
    let cards = cut["cards"].as_array().unwrap();
    assert!(
        cards
            .iter()
            .any(|card| card["question"] == json!(newest.question)),
        "{} of 61 questions, without the newest",
        cards.len()
    );
}

/// "A `v` other than 1 is refused."
#[tokio::test]
async fn another_version_is_refused_everywhere() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let tokens = json!({ "v": 2, "environment": "production", "alert": "ab".repeat(32) });
    let reply = rig
        .client
        .send(
            "PUT",
            "/v1/push",
            Some(&phone.token),
            tokens.to_string().as_bytes(),
        )
        .await;
    assert_eq!(reply.status, 400);
    let who = json!({ "v": 2, "device": phone.device });
    let reply = rig.client.post("/v1/session/challenge", &who).await;
    assert_eq!(reply.status, 400);
}

/// A connection that finished its handshake and then says nothing, and one that
/// goes quiet after a request, are closed after the time for a head.
#[tokio::test]
async fn a_quiet_connection_is_closed() {
    let state = http_support::private_dir();
    let limits = Limits {
        head: Duration::from_millis(700),
        ..roomy()
    };
    let rig = Rig::with(state.path(), limits).await;
    let mut silent = rig.client.connect().await.unwrap();
    let mut used = rig.client.connect().await.unwrap();
    used.request("GET", "/v1/ping", None, b"").await.ok();
    let started = Instant::now();
    assert!(silent.closed().await);
    assert!(used.closed().await);
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// A long poll is longer than the time for a head and must survive it.
#[tokio::test]
async fn the_limit_for_heads_does_not_end_a_long_poll() {
    let state = http_support::private_dir();
    let limits = Limits {
        head: Duration::from_millis(400),
        body: Duration::from_millis(400),
        write: Duration::from_millis(400),
        ..roomy()
    };
    let rig = Rig::with(state.path(), limits).await;
    let phone = rig.signed_in(1).await;
    let revision = phone.state().await["rev"].clone();
    let path = format!("/v1/state?since={revision}&wait=2");
    let started = Instant::now();
    let same = rig.client.get(&path, &phone.token).await.ok();
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert_eq!(same["rev"], revision);
}

/// The disk is full and the phone is lost. The owner is told that something
/// went wrong, but the phone has no rights left all the same.
#[tokio::test]
async fn a_revocation_counts_although_it_cannot_be_recorded() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    rig.record.full.store(true, Ordering::SeqCst);
    let removal = rig.server.revoke(&phone.device).await.unwrap();
    assert_eq!(removal.devices, [phone.device]);
    assert!(removal.unfinished.is_some());
    let open = rig.devices.unfinished();
    assert_eq!(open.len(), 1);
    assert!(open[0].lasts, "devices.json could be written");
    assert_eq!(phone.answer(&press).await["result"], "unauthorized");
    assert_eq!(rig.client.get("/v1/state", &phone.token).await.status, 401);
    let reloaded = yebisu_bell::devices::Devices::load(state.path()).unwrap();
    assert!(reloaded.list().is_empty());
    // The record is without the line until there is room, and then gets it once.
    let revoked = Event::DeviceRevoked {
        device: phone.device,
    };
    assert!(!rig.record.lines().contains(&revoked));
    rig.record.full.store(false, Ordering::SeqCst);
    eventually("the line is written", || {
        rig.devices.unfinished().is_empty()
    })
    .await;
    assert!(rig.server.revoke(&phone.device).await.is_err());
    let lines = rig.record.lines();
    assert_eq!(lines.iter().filter(|line| **line == revoked).count(), 1);
}

/// Everybody presses at once, on every device, for both choices. Exactly one
/// press reaches the agent, and exactly one device is told so.
#[tokio::test]
async fn many_presses_at_once_apply_one() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let mut phones = Vec::new();
    for seed in 1..=4 {
        phones.push(rig.phone(seed).await);
    }
    for round in 0..5u8 {
        let card = rig.origin.ask(round, "git push").await;
        let mut presses = tokio::task::JoinSet::new();
        for (index, phone) in phones.iter().enumerate() {
            let index = u8::try_from(index).unwrap();
            for (choice, level) in [("c1", Level::Unlocked), ("c2", Level::Locked)] {
                let number = round * 16 + index * 2 + u8::from(choice == "c2");
                let body = phone.press(&card, choice, level, number);
                let body = serde_json::to_value(body).unwrap();
                for _ in 0..2 {
                    let (client, body) = (phone.client.clone(), body.clone());
                    presses.spawn(async move { client.post("/v1/answer", &body).await.ok() });
                }
            }
        }
        let mut winners = Vec::new();
        while let Some(reply) = presses.join_next().await {
            let reply = reply.unwrap();
            if reply["result"] == "applied" {
                winners.push(reply["request"].clone());
            } else {
                assert_eq!(reply["result"], json!("closed"));
                assert_eq!(reply["detail"], json!("answered"));
            }
        }
        winners.dedup();
        assert_eq!(winners.len(), 1);
        let committed = rig.origin.seen.lock().unwrap().committed.clone();
        assert_eq!(committed.len(), usize::from(round) + 1);
        assert_eq!(json!(committed[usize::from(round)].request), winners[0]);
    }
    let unreachable = |line: &Event| matches!(line, Event::AnswerDecided { outcome, .. } if *outcome == Outcome::HostUnreachable);
    assert!(!rig.record.lines().iter().any(unreachable));
}

/// A phone cannot make its own keys, or those of its hub's other devices, into
/// a "watch" that outlives it.
#[tokio::test]
async fn a_phone_cannot_enrol_itself_as_its_watch() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let mut twin = Phone::new(1, rig.client.clone());
    twin.kind = "watch";
    let body = phone.vouch(&twin).await;
    let reply = rig
        .client
        .post_as("/v1/devices/watch", &phone.token, &body)
        .await;
    assert_eq!((reply.status, reply.error().as_str()), (409, "refused"));
    let kept = rig.devices.get(&phone.device).unwrap();
    let DeviceKeys { presence, .. } = kept.keys;
    assert!(presence.is_some() && kept.enrolled_by.is_none());
}
