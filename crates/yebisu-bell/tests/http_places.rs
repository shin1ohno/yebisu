//! A crowd at the door: strangers take every connection there is. Whoever has
//! said who it is keeps its own.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use axum::{Extension, routing::get};
use http_support::{Client, Rig, client::Connection, roomy};
use serde_json::json;
use std::{net::SocketAddr, time::Duration};
use tokio::net::TcpStream;
use yebisu_bell::http::{Guest, Limits, Options, Place, Server};
use yebisu_bell_core::{id::DeviceId, trust::Level};

fn few() -> Limits {
    Limits {
        connections: 6,
        ..roomy()
    }
}

/// Many times more connections than there are places. The last ones stay open.
async fn crowd(address: SocketAddr) -> Vec<TcpStream> {
    let mut crowd = Vec::new();
    for _ in 0..40 {
        crowd.push(TcpStream::connect(address).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    crowd
}

#[tokio::test]
async fn a_crowd_ends_neither_a_long_poll_nor_an_answer() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), few()).await;
    let phone = rig.signed_in(1).await;
    let revision = phone.state().await["rev"].clone();
    let mut poll = rig.client.connect().await.unwrap();
    let head = format!(
        "GET /v1/state?since={revision}&wait=25 HTTP/1.1\r\nHost: hub\r\nAuthorization: Bearer {}\r\n\r\n",
        phone.token
    );
    poll.write(head.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let _first = crowd(rig.server.address()).await;
    let card = rig.origin.ask(1, "git push").await;
    let news = poll.reply().await.unwrap().ok();
    assert_eq!(news["cards"][0]["question"], json!(card.question));

    // The door is still full, and the agent takes its time.
    rig.origin.seen.lock().unwrap().hand_over = Duration::from_millis(600);
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    let body = serde_json::to_vec(&press).unwrap();
    let mut answer = rig.client.connect().await.unwrap();
    let head = format!(
        "POST /v1/answer HTTP/1.1\r\nHost: hub\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    answer
        .write(&[head.as_bytes(), &body].concat())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let _second = crowd(rig.server.address()).await;
    assert_eq!(answer.reply().await.unwrap().ok()["result"], "applied");
}

/// A phone keeps its connection between two requests. Each of the calls that
/// prove who it is without a session is enough for that; a ping is not.
#[tokio::test]
async fn a_signature_keeps_a_connection() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), few()).await;
    let phone = rig.phone(1).await;
    let proof = phone.proof(&phone.everyday, &[]).await.to_string();
    let receipts = phone.receipts("[]");
    for (method, path, body, stays) in [
        ("POST", "/v1/session", proof.as_str(), true),
        ("POST", "/v1/receipts", &receipts, true),
        ("GET", "/v1/ping", "", false),
    ] {
        let mut connection = rig.client.connect().await.unwrap();
        let reply = connection.request(method, path, None, body.as_bytes());
        reply.await.ok();
        let _crowd = crowd(rig.server.address()).await;
        if stays {
            let again = connection.request("GET", "/v1/ping", None, b"").await;
            assert_eq!(again.status, 200, "{path}");
        } else {
            assert!(connection.closed().await, "{path}");
        }
    }
}

/// The route for linked hosts keeps its connections for days. It says itself
/// which of them have proved who they are.
#[tokio::test]
async fn a_route_can_keep_its_connections() {
    let (state, other) = (http_support::private_dir(), http_support::private_dir());
    let rig = Rig::start(state.path()).await;
    let known = get(|Extension(place): Extension<Place>| async move {
        place.prove(Guest::Device(DeviceId::from_bytes([1; 16])));
        std::future::pending::<()>().await;
    });
    let unknown = get(std::future::pending::<()>);
    let server = Server::start(Options {
        state_dir: other.path().to_owned(),
        listen: ([127, 0, 0, 1], 0).into(),
        hub: rig.hub.clone(),
        devices: rig.devices.clone(),
        record: rig.record.clone(),
        clock: rig.clock.clone(),
        limits: few(),
        extra: axum::Router::new()
            .route("/known", known)
            .route("/unknown", unknown),
    })
    .await
    .unwrap();
    let client = Client::new(server.address(), server.fingerprint());
    let open = async |path: &str| {
        let mut connection = client.connect().await.unwrap();
        let head = format!("GET {path} HTTP/1.1\r\nHost: hub\r\n\r\n");
        connection.write(head.as_bytes()).await.unwrap();
        connection
    };
    let (mut known, mut unknown) = (open("/known").await, open("/unknown").await);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let _crowd = crowd(server.address()).await;
    assert!(unknown.closed().await);
    let still = tokio::time::timeout(Duration::from_millis(200), known.closed()).await;
    assert!(still.is_err(), "it was closed");
    drop(server);
    assert!(known.closed().await);
}

/// Opens connections with this request until there are no more places.
async fn hold(rig: &Rig, head: &str, body: &str) -> Vec<Connection> {
    let mut held = Vec::new();
    for _ in 0..PLACES {
        let mut connection = rig.client.connect().await.unwrap();
        let request = format!(
            "{head}\r\nHost: hub\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        connection.write(request.as_bytes()).await.unwrap();
        assert_eq!(connection.reply().await.unwrap().status, 200);
        held.push(connection);
    }
    held
}

const PLACES: usize = 40;

fn full() -> Limits {
    Limits {
        connections: PLACES,
        ..roomy()
    }
}

/// A stolen phone fills the server, before it is revoked and after.
#[tokio::test]
async fn one_device_cannot_lock_the_others_out() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), full()).await;
    let (owner, stolen) = (rig.signed_in(1).await, rig.signed_in(2).await);
    let head = format!(
        "GET /v1/state HTTP/1.1\r\nAuthorization: Bearer {}",
        stolen.token
    );
    let mut held = hold(&rig, &head, "").await;
    let mut own = Vec::new();
    for _ in 0..5 {
        let mut connection = rig.client.connect().await.unwrap();
        let state = connection.request("GET", "/v1/state", Some(&owner.token), b"");
        assert_eq!(state.await.status, 200);
        own.push(connection);
    }
    rig.server.revoke(&stolen.device).await.unwrap();
    // The reply that says so still arrives.
    let last = held.last_mut().unwrap();
    let refused = last.request("GET", "/v1/state", Some(&stolen.token), b"");
    assert_eq!(refused.await.status, 401);
    // Nothing of what it holds is left when others knock.
    let _crowd = crowd(rig.server.address()).await;
    for connection in &mut held {
        assert!(connection.closed().await);
    }
    for connection in &mut own {
        let state = connection.request("GET", "/v1/state", Some(&owner.token), b"");
        assert_eq!(state.await.status, 200);
    }
}

/// Every host that ever got an answer has its envelope.
#[tokio::test]
async fn a_copied_answer_proves_nothing_about_who_sent_it() {
    let state = http_support::private_dir();
    let rig = Rig::with(state.path(), full()).await;
    let phone = rig.signed_in(1).await;
    let card = rig.origin.ask(1, "git push").await;
    let press = phone.press(&card, "c1", Level::Unlocked, 1);
    let body = serde_json::to_string(&press).unwrap();
    let mut held = hold(&rig, "POST /v1/answer HTTP/1.1", &body).await;
    let _crowd = crowd(rig.server.address()).await;
    // The first one was the phone's.
    let again = held[0].request("GET", "/v1/ping", None, b"").await;
    assert_eq!(again.status, 200);
    for connection in &mut held[1..] {
        assert!(connection.closed().await);
    }
}
