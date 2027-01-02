//! What a removed device still gets from Apple: nothing but an empty notice in
//! the place of each one that it may have, and the end of its Live Activity.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(dead_code)]
mod apns_support;
#[allow(dead_code)]
mod push_support;

use apns_support::{Apple, Seen, gate, hex_token, ok, rest, slow};
use push_support::{Hub, Setup, device, question, running};
use yebisu_bell::{clock::SystemClock, push::PushDevice};
use yebisu_bell_core::record::PushStatus;

/// With everything that iOS gives an app, so that each kind of push can go out.
fn whole() -> PushDevice {
    let now_ms = SystemClock::shared().wall_ms();
    PushDevice {
        activity: running(1, now_ms),
        ..device(1)
    }
}

/// To any token of device 1.
fn is_lost(push: &Seen) -> bool {
    push.token == hex_token(1) || push.token == hex_token(0x21)
}

fn remove_first(hub: &Hub) {
    hub.devices.send_replace(vec![device(2)].into());
}

/// A phone that is switched off gets from Apple what came last under the same
/// identifier, also days later. So the question must not be the last word.
#[tokio::test]
async fn what_waits_at_apple_is_replaced_with_nothing() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of(vec![whole(), device(2)]).start(&apple);
    hub.ask(1).await;
    hub.ask(2).await;
    let asked = |seen: &[Seen]| seen.iter().filter(|one| one.is("ask")).count() == 4;
    let before = apple.until(asked).await.len();
    rest(300).await;
    let before = apple.seen().len().max(before);
    remove_first(&hub);
    rest(400).await;
    hub.ask(3).await;
    hub.close(1).await;
    rest(1_500).await;

    let after = apple.seen().split_off(before);
    let lost: Vec<_> = after.iter().filter(|push| is_lost(push)).collect();
    let last: Vec<_> = lost.iter().filter(|push| push.is("farewell")).collect();
    assert_eq!((last.len(), lost.len()), (2, 3), "{lost:?}");
    for number in [1, 2] {
        let id = question(number).to_string();
        let one = last.iter().find(|push| push.text("question") == id);
        let one = one.expect("no replacement");
        assert_eq!(one.header("apns-collapse-id"), id);
        assert_eq!(one.body["open"], 0, "not even how many wait");
    }
    let end = lost.iter().find(|push| push.is("end")).unwrap();
    assert_eq!(end.body["question"], serde_json::Value::Null);
    assert_eq!(
        (&end.body["open"], &end.body["working"]),
        (&0.into(), &0.into())
    );
    // The other device goes on as if nothing had happened.
    let others = |kind: &str| {
        let other = |push: &&Seen| push.token == hex_token(2) && push.is(kind);
        after.iter().filter(other).count()
    };
    assert_eq!(
        (others("ask"), others("gone"), others("farewell")),
        (1, 1, 0)
    );
}

/// Only one push can be under way, and it belongs to another device. An alert and
/// an update of the Live Activity wait behind it when the device is removed.
#[tokio::test]
async fn what_waits_behind_another_push_is_called_back() {
    let apple = Apple::start(|push| {
        if push.token == hex_token(2) {
            slow(700)
        } else {
            ok()
        }
    })
    .await;
    let gate = gate::Gate::before(apple.address).await;
    let hub = Setup::of(vec![device(2)]).start_at(gate.address);
    hub.ask(1).await;
    apple.count(1).await;
    hub.devices.send_replace(vec![whole(), device(2)].into());
    rest(50).await;
    hub.ask(2).await;
    rest(200).await;
    remove_first(&hub);
    rest(2_500).await;
    let lost: Vec<_> = apple.seen().into_iter().filter(is_lost).collect();
    let kinds: Vec<_> = lost.iter().map(|push| push.text("type")).collect();
    assert_eq!(kinds, ["end"], "its activity ends, and that is all");
    let id = device(1).device;
    let lines = hub.record.attempts();
    let skipped = lines
        .iter()
        .filter(|line| line.device == id && line.status == PushStatus::Skipped);
    assert_eq!(skipped.count(), 2, "{lines:?}");
}

/// The question itself is on its way when the device goes. Whether it arrived is
/// not known, so it is replaced, and only after it.
#[tokio::test]
async fn a_question_on_its_way_is_replaced_after_it() {
    let apple = Apple::start(|push| if push.is("ask") { slow(400) } else { ok() }).await;
    let hub = Setup::of(vec![device(1), device(2)]).start(&apple);
    hub.ask(1).await;
    apple.count(2).await;
    remove_first(&hub);
    rest(1_500).await;
    let lost: Vec<_> = apple.seen().into_iter().filter(is_lost).collect();
    let kinds: Vec<_> = lost.iter().map(|push| push.text("type")).collect();
    assert_eq!(kinds, ["ask", "farewell"]);
}
