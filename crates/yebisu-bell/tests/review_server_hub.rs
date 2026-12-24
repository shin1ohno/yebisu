//! Written by the independent review of the hub: links that come and go, and
//! connections that leave HTTP. A test marked `finding` shows a defect and
//! fails today; run them with `-- --ignored`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use axum::{body::Body, extract::Request, response::Response, routing::get};
use http_support::{Client, Record, Rig, eventually, origin::ask, roomy};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt as _,
    sync::{Notify, mpsc, watch},
};
use yebisu_bell::{
    clock::SystemClock,
    http::{Limits, Options, Server},
    hub::{Hub, HubEvent, HubRecord, Written},
    origin::{OriginEvent, OriginHandle},
};
use yebisu_bell_core::{
    card::Card,
    id::{Epoch, HostId},
    record::Event,
    trust::Level,
};

const HOST: HostId = http_support::HOST;
const SATELLITE: HostId = HostId::from_bytes([8; 32]);

fn snapshot(cards: Vec<Card>) -> OriginEvent {
    OriginEvent::Snapshot {
        name: "studio".to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        cards,
        agents: Vec::new(),
    }
}

fn hub(record: Arc<dyn HubRecord>) -> (Hub, mpsc::Receiver<HubEvent>) {
    let (_, roster) = watch::channel(Arc::default());
    Hub::new(HOST, roster, record, SystemClock::shared())
}

/// Gives every byte that arrives after the upgrade to the test.
async fn upgrade(mut request: Request, bytes: mpsc::Sender<u8>) -> Response {
    let upgraded = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        let mut io = hyper_util::rt::TokioIo::new(upgraded.await.unwrap());
        // 0 says that the connection has left HTTP.
        let mut byte = 0;
        while bytes.send(byte).await.is_ok() {
            match io.read_u8().await {
                Ok(next) => byte = next,
                Err(_) => break,
            }
        }
    });
    Response::builder()
        .status(101)
        .header("connection", "upgrade")
        .header("upgrade", "websocket")
        .body(Body::empty())
        .unwrap()
}

/// A second server on the same hub, with a route like the one for links.
async fn linking(rig: &Rig, state: &std::path::Path) -> (Server, Client, mpsc::Receiver<u8>) {
    let (sender, bytes) = mpsc::channel(8);
    let route = get(move |request: Request| upgrade(request, sender.clone()));
    let server = Server::start(Options {
        state_dir: state.to_owned(),
        listen: ([127, 0, 0, 1], 0).into(),
        hub: rig.hub.clone(),
        devices: rig.devices.clone(),
        record: rig.record.clone(),
        clock: rig.clock.clone(),
        limits: Limits {
            connections_per_address: 1,
            ..roomy()
        },
        extra: axum::Router::new().route("/v1/link", route),
    })
    .await
    .unwrap();
    let client = Client::new(server.address(), server.fingerprint());
    (server, client, bytes)
}

const LINK: &[u8] =
    b"GET /v1/link HTTP/1.1\r\nHost: hub\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";

/// An upgraded connection is still a connection: it holds a socket and memory.
#[tokio::test]
#[ignore = "finding: an upgraded connection gives its place back while it is still open"]
async fn an_upgraded_connection_keeps_its_place() {
    let state = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let (_server, client, mut bytes) = linking(&rig, other.path()).await;
    let mut open = Vec::new();
    for _ in 0..20 {
        let Ok(mut link) = client.connect().await else {
            break;
        };
        link.write(LINK).await.unwrap();
        assert_eq!(bytes.recv().await, Some(0));
        open.push(link);
    }
    assert_eq!(open.len(), 1, "one connection is allowed per address");
}

/// "Dropping it closes every connection."
#[tokio::test]
#[ignore = "finding: an upgraded connection outlives the server"]
async fn dropping_the_server_ends_upgraded_connections() {
    let state = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let (server, client, mut bytes) = linking(&rig, other.path()).await;
    let mut link = client.connect().await.unwrap();
    link.write(LINK).await.unwrap();
    assert_eq!(bytes.recv().await, Some(0));
    drop(server);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let _ = link.write(b"x").await;
    let still = tokio::time::timeout(Duration::from_secs(1), bytes.recv()).await;
    assert!(!matches!(still, Ok(Some(b'x'))), "the server still listens");
}

/// The owner unlinks a host whose question is on the Lock Screen. Without the
/// end of that question nobody takes the notice away.
#[tokio::test]
#[ignore = "finding: detach drops a host's open questions without a Closed event"]
async fn unlinking_a_host_ends_its_questions() {
    let (hub, mut news) = hub(Arc::new(Record::default()));
    let card = ask(SATELLITE, 1, "git push");
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (events, receiver) = mpsc::channel(4);
    hub.attach(handle, receiver).unwrap();
    events.send(snapshot(vec![card.clone()])).await.unwrap();
    assert_eq!(news.recv().await, Some(HubEvent::Asked(Box::new(card))));
    hub.detach(&SATELLITE);
    assert!(hub.state().borrow().cards.is_empty());
    drop(events);
    let end = tokio::time::timeout(Duration::from_secs(1), news.recv()).await;
    assert!(matches!(end, Ok(Some(HubEvent::Closed { .. }))), "{end:?}");
}

/// A satellite reconnects, and its new connection breaks before the first
/// snapshot. The host was up and is down now, which the record must say.
#[tokio::test]
#[ignore = "finding: a link that breaks right after a reconnect leaves no link_down line"]
async fn every_link_that_went_up_is_seen_going_down() {
    let record = Arc::new(Record::default());
    let (hub, _news) = hub(record.clone());
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (first, receiver) = mpsc::channel(4);
    hub.attach(handle, receiver).unwrap();
    first.send(snapshot(Vec::new())).await.unwrap();
    eventually("the link is up", || {
        record.lines() == [Event::LinkUp { host: SATELLITE }]
    })
    .await;
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (second, receiver) = mpsc::channel::<OriginEvent>(4);
    hub.attach(handle, receiver).unwrap();
    drop((first, second));
    eventually("the host is unreachable", || {
        !hub.state().borrow().hosts[0].reachable
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let down = Event::LinkDown { host: SATELLITE };
    assert!(record.lines().contains(&down), "{:?}", record.lines());
}

/// Lets the first write wait until it is told to go on.
#[derive(Default)]
struct SlowStart {
    started: AtomicBool,
    go: Notify,
}

impl HubRecord for SlowStart {
    fn write(&self, _events: Vec<Event>) -> Written<'_> {
        let first = !self.started.swap(true, Ordering::SeqCst);
        Box::pin(async move {
            if first {
                self.go.notified().await;
            }
            Ok(())
        })
    }
}

/// The first connection has shown a question and still waits for its line in
/// the record when the satellite comes back and no longer has that question.
/// Its start must not be told after its end: the notice would never go away.
/// A record that syncs several lines at once wakes both connections together;
/// this one makes the order certain instead of likely.
#[tokio::test]
#[ignore = "finding: news of a replaced connection arrive after those of the new one"]
async fn the_end_of_a_question_comes_after_its_start() {
    let record = Arc::new(SlowStart::default());
    let (hub, mut news) = hub(record.clone());
    let card = ask(SATELLITE, 1, "git push");
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (first, receiver) = mpsc::channel(4);
    hub.attach(handle, receiver).unwrap();
    first.send(snapshot(vec![card.clone()])).await.unwrap();
    eventually("the question is shown", || {
        hub.question(&card.question).is_ok()
    })
    .await;
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (second, receiver) = mpsc::channel(4);
    hub.attach(handle, receiver).unwrap();
    second.send(snapshot(Vec::new())).await.unwrap();
    eventually("the question is gone", || {
        hub.question(&card.question).is_err()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    record.go.notify_one();
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop((first, second));
    let mut told = Vec::new();
    while let Ok(event) = news.try_recv() {
        told.push(matches!(event, HubEvent::Asked(_)));
    }
    assert_ne!(
        told.last(),
        Some(&true),
        "the question starts last: {told:?}"
    );
}

/// A satellite's link hangs, and a device repeats one press to it. Each copy
/// holds a place for two minutes, so 64 of them are one every two seconds. The
/// other hosts are healthy.
#[tokio::test]
#[ignore = "finding: copies of one press to a hung host use up the places of all hosts"]
async fn a_hung_host_does_not_stop_the_answers_to_others() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.phone(1).await;
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (_events, receiver) = mpsc::channel(4);
    rig.hub.attach(handle, receiver).unwrap();
    let hung = phone.press(&ask(SATELLITE, 9, "ls"), "c1", Level::Unlocked, 9);
    for _ in 0..64 {
        let (hub, hung) = (rig.hub.clone(), hung.clone());
        let given_up = tokio::time::timeout(Duration::from_millis(20), hub.answer(hung)).await;
        assert!(given_up.is_err());
    }
    let card = rig.origin.ask(1, "git push").await;
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    let body = serde_json::to_value(&press).unwrap();
    let reply = rig.client.post("/v1/answer", &body).await;
    assert_eq!(reply.status, 200, "{}", reply.error());
}

/// A satellite goes away and comes back many times with the same questions.
/// Each is reported to the push side once, or the phone rings for it again.
#[tokio::test]
async fn a_flapping_link_rings_once() {
    let state = tempfile::tempdir().unwrap();
    let mut rig = Rig::start(state.path()).await;
    let card = ask(SATELLITE, 1, "git push");
    for _ in 0..10 {
        let (handle, _requests) = OriginHandle::new(SATELLITE);
        let (events, receiver) = mpsc::channel(4);
        rig.hub.attach(handle, receiver).unwrap();
        events.send(snapshot(vec![card.clone()])).await.unwrap();
        eventually("it is shown", || {
            rig.hub
                .state()
                .borrow()
                .hosts
                .get(1)
                .is_some_and(|host| host.reachable)
        })
        .await;
        drop(events);
        eventually("the link is down", || {
            !rig.hub.state().borrow().hosts[1].reachable
        })
        .await;
        assert_eq!(rig.hub.state().borrow().cards, std::slice::from_ref(&card));
    }
    let mut asked = 0;
    while let Ok(event) = rig.events.try_recv() {
        asked += usize::from(matches!(event, HubEvent::Asked(_)));
    }
    assert_eq!(asked, 1);
}
