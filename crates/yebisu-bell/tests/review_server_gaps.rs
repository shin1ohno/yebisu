//! Written by the independent review. The passing tests here cover code that
//! could be removed without any other test noticing. The one marked `finding`
//! shows a defect and fails today.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{
    Record, Rig,
    device::{key, public},
    eventually,
    origin::{agent, ask},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};
use yebisu_bell::{
    clock::SystemClock,
    devices::{DeviceKind, Devices, NewDevice},
    hub::{Hub, HubRecord, Written},
    origin::{OriginEvent, OriginHandle},
};
use yebisu_bell_core::{
    id::{DeviceId, Epoch, HostId, PushId},
    record::{Event, Seen},
    trust::DeviceKeys,
};

const SATELLITE: HostId = HostId::from_bytes([8; 32]);
const DEVICE: DeviceId = DeviceId::from_bytes([1; 16]);

/// A lost phone watches a terminal, or loads evidence or changes, from a host
/// that takes its time. The revocation ends each of these requests at once.
#[tokio::test]
async fn a_revocation_ends_whatever_the_phone_waits_for() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let card = ask(SATELLITE, 1, "git push");
    let (handle, mut requests) = OriginHandle::new(SATELLITE);
    let (events, receiver) = mpsc::channel(4);
    rig.hub.attach(handle, receiver).unwrap();
    let snapshot = OriginEvent::Snapshot {
        name: "studio".to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        cards: vec![card.clone()],
        agents: vec![agent("slow")],
    };
    events.send(snapshot).await.unwrap();
    eventually("the question is shown", || {
        rig.hub.question(&card.question).is_ok()
    })
    .await;
    let mut waiting = Vec::new();
    let mut held = Vec::new();
    for path in [
        "/v1/agents/slow/screen?since=1&wait=25".to_owned(),
        format!("/v1/questions/{}", card.question),
        format!("/v1/questions/{}/changes", card.question),
    ] {
        let (client, token) = (rig.client.clone(), phone.token.clone());
        waiting.push(tokio::spawn(async move { client.get(&path, &token).await }));
        held.push(requests.recv().await.unwrap());
    }
    let started = Instant::now();
    rig.server.revoke(&phone.device).await.unwrap();
    for reply in waiting {
        assert_eq!(reply.await.unwrap().status, 401);
    }
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(held);
}

/// The owner revokes a phone while the same phone is being paired again. The
/// new pairing may stand under a new name, but the revoked identifier is over.
/// The long name only makes the file slow to write, which is when it matters.
#[test]
fn a_device_revoked_while_it_pairs_again_does_not_come_back() {
    let state = tempfile::tempdir().unwrap();
    let devices = Devices::load(state.path()).unwrap();
    let phone = || NewDevice {
        name: "iPhone ".repeat(100_000),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(&key(1, 1)),
            presence: Some(public(&key(1, 2))),
        },
        seal: public(&key(1, 3)),
        enrolled_by: None,
    };
    for round in 0..12u64 {
        let device = devices.add(phone(), 1).unwrap();
        let same = phone();
        std::thread::scope(|scope| {
            let again = scope.spawn(|| devices.add(same, 2));
            std::thread::sleep(Duration::from_millis(2 * round));
            assert_eq!(devices.forget(&device), [device]);
            devices.save().unwrap();
            let _ = again.join().unwrap();
        });
        assert!(devices.get(&device).is_none(), "round {round}");
        assert!(!devices.roster().borrow().contains_key(&device));
        devices.save().unwrap();
        let reloaded = Devices::load(state.path()).unwrap();
        assert_eq!(reloaded.list(), devices.list());
        for left in devices.list() {
            let _ = devices.forget(&left.device);
        }
    }
}

fn receipt(number: u8) -> Event {
    Event::Receipt {
        push: PushId::from_bytes([number; 16]),
        question: None,
        device: DEVICE,
        seen: Seen::Received,
        device_ms: 1,
        offset_ms: 0,
        error_ms: 0,
        opened: true,
        surface: "phone".to_owned(),
    }
}

/// The hub restarted before the device heard that its receipts were safe.
#[tokio::test]
async fn receipts_of_an_earlier_run_are_not_written_again() {
    let record = Arc::new(Record::default());
    let (_, roster) = watch::channel(Arc::default());
    let (hub, _events) = Hub::new(
        http_support::HOST,
        roster,
        record.clone(),
        SystemClock::shared(),
    );
    let known = (DEVICE, PushId::from_bytes([1; 16]), Seen::Received);
    hub.remember_receipts([known]).await;
    hub.receipts(DEVICE, vec![receipt(1), receipt(2)])
        .await
        .unwrap();
    assert_eq!(record.lines(), [receipt(2)]);
}

/// A disk that hangs instead of failing.
struct Hanging;

impl HubRecord for Hanging {
    fn write(&self, _events: Vec<Event>) -> Written<'_> {
        Box::pin(std::future::pending())
    }
}

/// The disk hangs, and a device sends its receipts again and again, each time
/// giving up. Every batch stays behind as a task that waits for its turn.
#[tokio::test]
#[ignore = "finding: receipt batches queue without a bound or a time limit behind a hanging record"]
async fn abandoned_receipts_do_not_pile_up() {
    let (_, roster) = watch::channel(Arc::default());
    let (hub, _events) = Hub::new(
        http_support::HOST,
        roster,
        Arc::new(Hanging),
        SystemClock::shared(),
    );
    for _ in 0..1_000 {
        let sent = hub.receipts(DEVICE, vec![receipt(1)]);
        let _ = tokio::time::timeout(Duration::ZERO, sent).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let alive = tokio::runtime::Handle::current()
        .metrics()
        .num_alive_tasks();
    assert!(alive <= 64, "{alive} batches wait");
}
