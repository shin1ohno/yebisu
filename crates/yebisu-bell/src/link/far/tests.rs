use super::*;
use crate::{
    clock::{SharedClock, SystemClock},
    devices::{DeviceKind, Devices, NewDevice},
    hub::{Hub, HubRecord, SharedRecord, Written},
    link::{
        book::{Book, Satellite},
        door::{Door, DoorParts},
    },
    paths::StateDir,
    testing::private_dir,
};
use p256::ecdsa::SigningKey;
use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, DuplexStream, duplex};
use yebisu_bell_core::{
    answer::Answer,
    id::{DeviceId, Digest, QuestionId, RequestId},
    record::Event,
    trust::{DeviceKeys, Level, PublicKey},
};

const HOST: HostId = HostId::from_bytes([8; 32]);

struct Nowhere;

impl HubRecord for Nowhere {
    fn write(&self, _: Vec<Event>) -> Written<'_> {
        Box::pin(async { Ok(()) })
    }
}

fn phone(seed: u8) -> NewDevice {
    let public = |seed: u8| {
        let key = SigningKey::from_slice(&[seed; 32]).unwrap();
        PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap()
    };
    NewDevice {
        name: format!("iPhone {seed}"),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(seed),
            presence: Some(public(seed + 50)),
        },
        seal: public(seed + 100),
        enrolled_by: None,
        voucher: None,
    }
}

fn answer(device: DeviceId) -> Box<Answer> {
    Box::new(Answer {
        v: 1,
        device,
        level: Level::Locked,
        question: QuestionId::from_bytes([1; 16]),
        host: HOST,
        digest: Digest::from_bytes([1; 32]),
        answers: Vec::new(),
        reply: None,
        request: RequestId::from_bytes([1; 16]),
        sent_ms: 0,
        surface: "notice".to_owned(),
        signature: String::new(),
    })
}

/// A hub with two phones and one linked host.
struct Bench {
    _folder: tempfile::TempDir,
    _addresses: watch::Sender<Arc<Vec<String>>>,
    devices: Arc<Devices>,
    door: Door,
    stays: DeviceId,
    leaves: DeviceId,
}

fn bench() -> Bench {
    let folder = private_dir();
    let state = StateDir::open(folder.path()).unwrap();
    let devices = Arc::new(Devices::load(folder.path()).unwrap());
    let stays = devices.add(phone(1), 1).unwrap();
    let leaves = devices.add(phone(2), 1).unwrap();
    let clock: SharedClock = SystemClock::shared();
    let record: SharedRecord = Arc::new(Nowhere);
    let host = HostId::from_bytes([7; 32]);
    let (hub, _) = Hub::new(host, devices.roster(), record.clone(), clock.clone());
    let book = Arc::new(Book::load(&state, clock.clone()).unwrap());
    let token = book.open().unwrap();
    let mini = Satellite {
        host: HOST,
        name: "mini".to_owned(),
        joined_ms: 1,
    };
    book.enter(&token, mini, "hub").unwrap();
    let door = Door::new(DoorParts {
        name: "hub".to_owned(),
        hub,
        devices: devices.clone(),
        book,
        record,
        copied: Vec::new(),
        clock,
    });
    let addresses = watch::Sender::default();
    door.open(addresses.subscribe());
    Bench {
        _folder: folder,
        _addresses: addresses,
        devices,
        door,
        stays,
        leaves,
    }
}

/// What the hub says next.
async fn hear(stream: &mut DuplexStream) -> Value {
    let length = stream.read_u32().await.unwrap();
    let mut body = vec![0; usize::try_from(length).unwrap()];
    stream.read_exact(&mut body).await.unwrap();
    serde_json::from_slice::<Value>(&body).unwrap()["say"].take()
}

/// The satellite must know of the removal before it gets an older answer once
/// more, however slowly it reads: then it tells what became of the answer, and
/// does not do it now.
#[tokio::test]
async fn a_removal_overtakes_answers_that_are_sent_again() {
    let bench = bench();
    let lane = Arc::new(Lane::default());
    let _told: Vec<_> = [bench.stays, bench.leaves]
        .into_iter()
        .map(|device| {
            let (reply, told) = oneshot::channel();
            let (id, now_ms) = (lane.number(), bench.door.0.age_ms());
            lane.leaves(id, answer(device), reply, 0, now_ms);
            told
        })
        .collect();
    // So narrow that the hub is never done with a frame before it is read.
    let (near, mut far) = duplex(64);
    let (reading, writing) = tokio::io::split(near);
    let door = bench.door.clone();
    let running = tokio::spawn(async move {
        let reading = Reading::new(reading, Vec::new(), 1 << 20);
        let writing = Writing::new(writing, 1 << 20);
        run(&door.0, HOST, lane, reading, writing).await
    });
    let first = hear(&mut far).await;
    assert_eq!(first["known"]["devices"].as_array().unwrap().len(), 2);
    // The first answer is on its way out.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(bench.devices.forget(&bench.leaves), [bench.leaves]);
    let asked = hear(&mut far).await;
    assert_eq!(
        asked["ask"]["ask"]["answer"]["device"],
        serde_json::json!(bench.stays)
    );
    let next = hear(&mut far).await;
    assert_eq!(next["known"]["devices"].as_array().unwrap().len(), 1);
    assert_eq!(
        next["known"]["removed"],
        serde_json::json!([bench.leaves]),
        "{next}"
    );
    let asked = hear(&mut far).await;
    assert_eq!(
        asked["ask"]["ask"]["answer"]["device"],
        serde_json::json!(bench.leaves)
    );
    running.abort();
}

/// It waited behind something else and has not left.
#[tokio::test]
async fn an_answer_of_a_removed_device_does_not_leave() {
    let bench = bench();
    let lane = Lane::default();
    let connection = Connection {
        door: &bench.door.0,
        host: HOST,
        lane: &lane,
        number: 1,
        waiting: Mutex::default(),
        held: bench.door.0.held.enter(HOST, 1),
    };
    let _ = bench.devices.forget(&bench.leaves);
    for (device, leaves) in [(bench.stays, true), (bench.leaves, false)] {
        let (reply, mut told) = oneshot::channel();
        let answer = answer(device);
        let asked = connection.ask(OriginRequest::Answer { answer, reply });
        assert_eq!(asked.is_some(), leaves);
        assert_eq!(
            told.try_recv().ok(),
            (!leaves).then_some(Outcome::Unauthorized)
        );
    }
}

/// Who is named to the owner after a removal.
#[tokio::test(start_paused = true)]
async fn a_host_counts_as_told_when_it_has_confirmed_the_newest_list() {
    let bench = bench();
    let gone = [bench.leaves];
    let names = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
    let soon = Duration::from_secs(15);
    // This program has just started, and the run before may have sent something.
    let heard = bench.door.heard(&gone).await;
    assert_eq!((heard.silent, heard.away), (names(&["mini"]), names(&[])));
    tokio::time::sleep(soon).await;
    let heard = bench.door.heard(&gone).await;
    assert_eq!((heard.silent, heard.away), (names(&[]), names(&["mini"])));

    let place = bench.door.0.held.enter(HOST, 1);
    // No list has left yet.
    assert_eq!(bench.door.heard(&gone).await.silent, names(&["mini"]));
    let first = place.leaves(vec![bench.stays, bench.leaves]);
    place.confirmed(first);
    let second = place.leaves(vec![bench.stays]);
    let silent = bench.door.heard(&gone).await;
    assert_eq!((silent.silent, silent.away), (names(&["mini"]), names(&[])));
    let heard = bench.door.heard(&gone);
    let (heard, ()) = tokio::join!(heard, async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        place.confirmed(second);
    });
    assert_eq!(heard, crate::link::held::Heard::default());

    // An older connection that ends late takes nothing from the newer one.
    let newer = bench.door.0.held.enter(HOST, 2);
    drop(place);
    newer.confirmed(newer.leaves(Vec::new()));
    assert_eq!(bench.door.heard(&gone).await.silent, names(&[]));

    // What had left for it may still be on its way for a moment.
    drop(newer);
    assert_eq!(bench.door.heard(&gone).await.silent, names(&["mini"]));
    tokio::time::sleep(soon).await;
    assert_eq!(bench.door.heard(&gone).await.away, names(&["mini"]));
}
