//! A device that was paired after the hosts had joined, and a known one that
//! vouches for it in the app. All of it with real programs.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::Phone;
use link_support::{Asking, Fleet, Site, finishing, paired, press, told};
use serde_json::{Value, json};
use yebisu_bell_core::id::DeviceId;

async fn waiting(phone: &Phone) -> Vec<Value> {
    let reply = phone
        .client
        .get("/v1/endorsements", &phone.token)
        .await
        .ok();
    assert_eq!(reply["v"], 1);
    reply["devices"].as_array().unwrap().clone()
}

async fn vouch(phone: &Phone, other: &Phone) {
    let body = json!({ "device": other.device, "signature": phone.vouches(other) });
    let reply = phone
        .client
        .post_as("/v1/endorse", &phone.token, &body)
        .await
        .ok();
    assert!(reply["now_ms"].is_u64(), "{reply}");
}

/// How `site` lists this device.
fn at(site: &Site, device: DeviceId) -> Value {
    let devices = site.host.json("devices").0;
    let mut devices = devices.as_array().unwrap().iter();
    let found = devices.find(|known| known["device"] == json!(device));
    found.cloned().unwrap_or_default()
}

async fn accepted(site: &Site, device: DeviceId) {
    http_support::eventually("a device to be accepted", || {
        at(site, device)["accepted"] == true
    })
    .await;
}

fn enrolled(site: &Site) -> Vec<(Value, Value)> {
    let mut lines = site.host.record();
    lines.retain(|line| line["event"] == "device_paired");
    let pair = |line: &Value| (line["device"].clone(), line["by"].clone());
    lines.iter().map(pair).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_signature_lets_a_new_device_in_everywhere() {
    let mut fleet = Fleet::new(&["mini", "nas"]).await;
    assert!(waiting(&fleet.phone).await.is_empty(), "nobody is new");
    let tablet = paired(&fleet.hub, 2).await;
    let state = fleet.satellites[0].host.state();
    let agent = tokio::spawn(finishing(Asking::new(&state, "echo one")));
    let card = fleet.card("echo one").await;
    let phone = std::mem::replace(&mut fleet.phone, tablet);
    let early = press(&fleet.phone, &card, "allow", 1);
    assert_eq!(told(&fleet, &early).await, "unauthorized");

    // What the app needs, and nothing about the one that asks.
    let mut listed = waiting(&phone).await;
    let named = || async {
        waiting(&phone)
            .await
            .first()
            .map(|one| one["hosts"].clone())
    };
    while named().await != Some(json!(["mini", "nas"])) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        listed = waiting(&phone).await;
    }
    assert_eq!(listed.len(), 1);
    let new = &listed[0];
    let claimed = fleet.phone.claim_body("");
    assert_eq!(new["device"], json!(fleet.phone.device));
    for field in ["name", "kind", "keys", "seal"] {
        assert_eq!(new[field], claimed[field], "{field}");
    }
    assert!(new["paired_ms"].as_u64().unwrap() > 1_700_000_000_000);
    // The new one is told of nobody: no host would take its word yet.
    assert!(waiting(&fleet.phone).await.is_empty());

    // One host is away meanwhile and learns it later.
    fleet.satellites[1].stop("TERM");
    vouch(&phone, &fleet.phone).await;
    assert!(waiting(&phone).await.is_empty(), "nobody signs twice");
    accepted(&fleet.satellites[0], fleet.phone.device).await;
    let answer = press(&fleet.phone, &card, "deny", 2);
    assert_eq!(told(&fleet, &answer).await, "applied");
    assert_eq!(agent.await.unwrap().is(), Some("deny"));
    fleet.satellites[1].start();
    accepted(&fleet.satellites[1], fleet.phone.device).await;
    for site in &fleet.satellites {
        http_support::eventually("its line", || !enrolled(site).is_empty()).await;
        assert_eq!(
            enrolled(site),
            [(json!(fleet.phone.device), json!(phone.device))]
        );
        assert_eq!(at(site, fleet.phone.device)["by"], json!(phone.device));
        assert_eq!(site.status()["unaccepted"], Value::Null);
    }

    // The tablet vouches for a third one, and then the phone is revoked.
    let third = paired(&fleet.hub, 3).await;
    http_support::eventually("the third one", || {
        at(&fleet.satellites[0], third.device)["accepted"] == false
    })
    .await;
    vouch(&fleet.phone, &third).await;
    accepted(&fleet.satellites[0], third.device).await;
    fleet.phone.client.get("/v1/state", &phone.token).await.ok();
    let revoke = fleet
        .hub
        .host
        .command(["revoke", "iPhone 1"])
        .output()
        .unwrap();
    // The other host has only just started again, so it cannot say that all is over.
    let said = String::from_utf8(revoke.stdout).unwrap();
    assert!(
        said.contains("Revoked.") && !said.contains("mini"),
        "{said}"
    );
    assert!(said.contains("NOT CONFIRMED by nas:"), "{said}");
    let mini = &fleet.satellites[0];
    http_support::eventually("the phone to go", || at(mini, phone.device).is_null()).await;
    // Both stay. The one that the lost phone let in is named.
    let named = mini.status()["to_check"].clone();
    assert_eq!(named.as_array().unwrap().len(), 1, "{named}");
    assert_eq!(named[0]["device"], json!(fleet.phone.device));
    assert!(
        at(mini, third.device)["accepted"] == true
            && at(mini, third.device)["by_revoked"].is_null()
    );
    let text = String::from_utf8(mini.host.run("status").stdout).unwrap();
    assert!(text.contains("LOOK AT IT"), "{text}");
    // The owner has looked.
    let digits = named[0]["check"].as_str().unwrap();
    let looked = mini
        .host
        .command(["devices", "accept", digits])
        .output()
        .unwrap();
    assert!(looked.status.success());
    assert!(String::from_utf8(looked.stdout).unwrap().contains(digits));
    assert_eq!(mini.status()["to_check"], Value::Null);
}

/// A phone brings its watch: whoever vouches for the phone need not know of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_watch_comes_with_its_phone() {
    let fleet = Fleet::new(&["mini"]).await;
    let other = paired(&fleet.hub, 2).await;
    let mut watch = Phone::new(3, other.client.clone());
    (watch.kind, watch.hub) = ("watch", other.hub);
    let body = other.vouch(&watch).await;
    let reply = other
        .client
        .post_as("/v1/devices/watch", &other.token, &body)
        .await
        .ok();
    watch.device = serde_json::from_value(reply["device"].clone()).unwrap();
    watch.sign_in().await;
    let mini = &fleet.satellites[0];
    http_support::eventually("the watch", || at(mini, watch.device)["accepted"] == false).await;
    let listed = waiting(&fleet.phone).await;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["device"], json!(other.device));
    assert!(
        waiting(&watch).await.is_empty(),
        "a watch can vouch for nobody"
    );
    vouch(&fleet.phone, &other).await;
    accepted(mini, watch.device).await;
    let by = |device, by| (json!(device), json!(by));
    let both = [
        by(other.device, fleet.phone.device),
        by(watch.device, other.device),
    ];
    // The status is a moment ahead of the record.
    http_support::eventually("two lines", || enrolled(mini).len() >= both.len()).await;
    assert_eq!(enrolled(mini), both);
    let agent = tokio::spawn(finishing(Asking::new(&mini.host.state(), "echo one")));
    let card = fleet.card("echo one").await;
    let answer = press(&watch, &card, "deny", 1);
    assert_eq!(told(&fleet, &answer).await, "applied");
    agent.await.unwrap();
}
