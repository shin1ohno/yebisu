//! A watch is paired by its phone, with the person's face or code.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{
    Phone, Rig,
    device::{key, public},
};
use serde_json::json;
use std::sync::atomic::Ordering;
use yebisu_bell::devices::{DeviceKind, Devices};
use yebisu_bell_core::{id::DeviceId, record::Event, trust::Level};

const PATH: &str = "/v1/devices/watch";

fn watch(rig: &Rig, seed: u8) -> Phone {
    let mut watch = Phone::new(seed, rig.client.clone());
    watch.kind = "watch";
    watch
}

#[tokio::test]
async fn a_phone_enrols_its_watch_and_takes_it_along_when_revoked() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let (phone, other) = (rig.signed_in(1).await, rig.signed_in(2).await);
    let mut watch = watch(&rig, 3);
    let body = phone.vouch(&watch).await;
    let reply = rig.client.post_as(PATH, &phone.token, &body).await.ok();
    watch.device = serde_json::from_value::<DeviceId>(reply["device"].clone()).unwrap();
    let stored = rig.devices.get(&watch.device).unwrap();
    assert_eq!(stored.kind, DeviceKind::Watch);
    assert_eq!(stored.enrolled_by, Some(phone.device));
    assert!(rig.record.lines().contains(&Event::DevicePaired {
        device: watch.device,
        kind: "watch".to_owned(),
        by: None
    }));

    // It answers and reads on its own.
    let card = rig.origin.ask(1, "git push").await;
    watch.sign_in().await;
    let press = watch.press(&card, "c1", Level::Unlocked, 1);
    assert_eq!(watch.answer(&press).await["result"], "applied");

    // The reply was lost: the phone asks again and gets the same watch.
    let again = phone.vouch(&watch).await;
    let again = rig.client.post_as(PATH, &phone.token, &again).await.ok();
    assert_eq!(again["device"], json!(watch.device));

    let mut gone = rig.server.revoke(&phone.device).await.unwrap().devices;
    gone.sort_unstable();
    let mut both = [phone.device, watch.device];
    both.sort_unstable();
    assert_eq!(gone, both);
    assert_eq!(rig.client.get("/v1/state", &watch.token).await.status, 401);
    assert_eq!(rig.devices.list().len(), 1);
    other.state().await;
}

#[tokio::test]
async fn a_watch_needs_the_phones_presence_key_over_its_own_keys() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let (phone, other) = (rig.signed_in(1).await, rig.signed_in(2).await);
    let watch = watch(&rig, 3);

    let mut swapped = phone.vouch(&watch).await;
    swapped["keys"]["everyday"] = json!(public(&key(9, 1)));
    let mut sealed = phone.vouch(&watch).await;
    sealed["seal"] = json!(public(&key(9, 3)));
    let mut renamed = phone.vouch(&watch).await;
    renamed["name"] = json!("Watch 4");
    let weak = {
        let mut everyday = Phone::new(1, rig.client.clone());
        everyday.device = phone.device;
        everyday.presence = everyday.everyday.clone();
        everyday.vouch(&watch).await
    };
    for body in [swapped, sealed, renamed, weak] {
        let reply = rig.client.post_as(PATH, &phone.token, &body).await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (401, "unauthorized")
        );
    }
    // Signed by one phone, sent in the session of another.
    let body = phone.vouch(&watch).await;
    let reply = rig.client.post_as(PATH, &other.token, &body).await;
    assert_eq!(reply.status, 401);
    // A key that already belongs to somebody.
    let mut taken = Phone::new(2, rig.client.clone());
    taken.kind = "watch";
    let body = phone.vouch(&taken).await;
    let reply = rig.client.post_as(PATH, &phone.token, &body).await;
    assert_eq!((reply.status, reply.error().as_str()), (409, "refused"));
    assert_eq!(rig.devices.list().len(), 2);
}

/// The hub keeps the name as it was signed. Eighteen names as long as a request
/// may be made its list so large that it did not start any more.
#[tokio::test]
async fn a_watch_has_no_longer_name_than_any_device() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let longest = format!("時計{}", "w".repeat(58));
    for (seed, name, status) in [
        (3, "w".repeat(65), 400),
        (3, "時".repeat(20_000), 400),
        (4, longest.clone(), 200),
    ] {
        let body = phone.vouch_as(&watch(&rig, seed), &name).await;
        let reply = rig.client.post_as(PATH, &phone.token, &body).await;
        assert_eq!(reply.status, status);
    }
    let [_, stored] = rig.devices.list().try_into().unwrap();
    assert_eq!(stored.voucher.unwrap().name, longest);
    Devices::load(state.path()).unwrap();
}

/// A watch cannot prove presence, so it can neither type nor enrol others.
#[tokio::test]
async fn a_watch_cannot_elevate_or_enrol() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let mut first = watch(&rig, 3);
    let body = phone.vouch(&first).await;
    let reply = rig.client.post_as(PATH, &phone.token, &body).await.ok();
    first.device = serde_json::from_value(reply["device"].clone()).unwrap();
    first.sign_in().await;
    let refused = first.elevate().await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (403, "needs_presence")
    );
    let body = first.vouch(&watch(&rig, 4)).await;
    let reply = rig.client.post_as(PATH, &first.token, &body).await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (403, "needs_presence")
    );
}

/// The phone asks a second time because the reply was lost, and just then the
/// disk is full. The watch was paired and stays so.
#[tokio::test]
async fn a_watch_that_cannot_be_recorded_again_stays_paired() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let watch = watch(&rig, 3);
    let body = phone.vouch(&watch).await;
    rig.client.post_as(PATH, &phone.token, &body).await.ok();
    let before = rig.devices.list();
    let body = phone.vouch(&watch).await;
    rig.record.full.store(true, Ordering::SeqCst);
    let reply = rig.client.post_as(PATH, &phone.token, &body).await;
    assert_eq!((reply.status, reply.error().as_str()), (503, "busy"));
    let after = rig.devices.list();
    assert_eq!(after.len(), 2);
    assert_eq!(after[1], before[1]);
    let reloaded = Devices::load(state.path()).unwrap();
    assert_eq!(reloaded.list().len(), 2);
}

/// A watch reads through its phone. The hub tells the phone which of its watches
/// are still paired, and at once when one is not any more.
#[tokio::test]
async fn a_phone_hears_which_of_its_watches_are_paired() {
    let state = http_support::private_dir();
    let rig = Rig::start(state.path()).await;
    let (phone, other) = (rig.signed_in(1).await, rig.signed_in(2).await);
    assert_eq!(phone.state().await["watches"], json!([]));
    let wait = |rev: &serde_json::Value| {
        let (client, token) = (rig.client.clone(), phone.token.clone());
        let path = format!("/v1/state?since={rev}&wait=25");
        tokio::spawn(async move { client.get(&path, &token).await.ok() })
    };

    let news = wait(&phone.state().await["rev"]);
    let mut watch = watch(&rig, 3);
    let body = phone.vouch(&watch).await;
    let done = rig.client.post_as(PATH, &phone.token, &body).await.ok();
    watch.device = serde_json::from_value(done["device"].clone()).unwrap();
    let limit = std::time::Duration::from_secs(3);
    let told = tokio::time::timeout(limit, news).await.unwrap().unwrap();
    let everyday = http_support::device::public(&watch.everyday);
    let listed = json!([{ "device": watch.device, "keys": { "everyday": everyday } }]);
    assert_eq!(told["watches"], listed);
    assert_eq!(other.state().await["watches"], json!([]), "not its own");
    watch.sign_in().await;
    assert!(watch.state().await["watches"].is_null());

    let news = wait(&phone.state().await["rev"]);
    rig.server.revoke(&watch.device).await.unwrap();
    let told = tokio::time::timeout(limit, news).await.unwrap().unwrap();
    assert_eq!(told["watches"], json!([]));
}
