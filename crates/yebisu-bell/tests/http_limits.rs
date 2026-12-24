//! Clients that are too large, too slow, too many or simply wrong.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod http_support;

use http_support::{Phone, Rig, roomy};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::{io::AsyncReadExt as _, net::TcpStream, task::JoinSet};
use yebisu_bell::http::Limits;
use yebisu_bell_core::trust::Level;

/// Limits short enough to wait for.
fn hasty() -> Limits {
    Limits {
        handshake: Duration::from_millis(1_500),
        head: Duration::from_millis(1_500),
        body: Duration::from_millis(1_500),
        write: Duration::from_millis(1_500),
        ..roomy()
    }
}

#[tokio::test]
async fn bodies_have_a_limit_whether_announced_or_not() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let largest = vec![b' '; 64 * 1024];
    let reply = rig.client.send("POST", "/v1/answer", None, &largest).await;
    assert_eq!((reply.status, reply.error().as_str()), (400, "malformed"));

    // Announced: refused without waiting for it.
    let mut connection = rig.client.connect().await.unwrap();
    connection
        .write(b"POST /v1/answer HTTP/1.1\r\nHost: hub\r\nContent-Length: 65537\r\n\r\n")
        .await
        .unwrap();
    let reply = connection.reply().await.unwrap();
    assert_eq!((reply.status, reply.error().as_str()), (413, "too_large"));
    assert!(connection.closed().await);

    // Not announced: refused as soon as it is too much.
    let mut connection = rig.client.connect().await.unwrap();
    connection
        .write(b"POST /v1/receipts HTTP/1.1\r\nHost: hub\r\nTransfer-Encoding: chunked\r\n\r\n")
        .await
        .unwrap();
    let chunk = [b"4000\r\n".as_slice(), &[b' '; 0x4000], b"\r\n"].concat();
    for _ in 0..5 {
        // The server may already have closed the connection.
        let _ = connection.write(&chunk).await;
    }
    let reply = connection.reply().await.unwrap();
    assert_eq!((reply.status, reply.error().as_str()), (413, "too_large"));
}

#[tokio::test]
async fn nonsense_is_refused_in_one_shape() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let deep = "[".repeat(60_000);
    for body in ["", "{", "null", "[]", "\u{0}", r#"{"v":1}"#, &deep] {
        for path in [
            "/v1/answer",
            "/v1/receipts",
            "/v1/pair/claim",
            "/v1/session",
        ] {
            let reply = rig.client.send("POST", path, None, body.as_bytes()).await;
            assert_eq!(
                (reply.status, reply.error().as_str()),
                (400, "malformed"),
                "{path}"
            );
        }
    }
    for (method, path, status, word) in [
        ("GET", "/", 404, "not_found"),
        ("GET", "/v1/../devices.json", 404, "not_found"),
        ("GET", "/v2/ping", 404, "not_found"),
        ("DELETE", "/v1/ping", 405, "not_allowed"),
        ("OPTIONS", "/v1/answer", 405, "not_allowed"),
        ("GET", "/v1/answer", 405, "not_allowed"),
    ] {
        let reply = rig.client.send(method, path, None, b"").await;
        assert_eq!(
            (reply.status, reply.error().as_str()),
            (status, word),
            "{path}"
        );
        for (name, value) in [
            ("cache-control", "no-store"),
            ("content-type", "application/json"),
            ("x-content-type-options", "nosniff"),
            ("referrer-policy", "no-referrer"),
            (
                "content-security-policy",
                "default-src 'none'; frame-ancestors 'none'",
            ),
        ] {
            assert_eq!(reply.header(name), Some(value));
        }
        assert_eq!(reply.header("access-control-allow-origin"), None);
    }
    let pong = rig.client.send("GET", "/v1/ping", None, b"").await;
    assert_eq!(pong.header("cache-control"), Some("no-store"));
    let pong = pong.ok();
    assert_eq!(
        (&pong["v"], &pong["hub"]),
        (&json!(1), &json!(http_support::HOST))
    );
}

#[tokio::test]
async fn heads_have_a_limit() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    for head in [
        format!(
            "GET /v1/ping HTTP/1.1\r\nHost: hub\r\nX-A: {}\r\n\r\n",
            "a".repeat(20_000)
        ),
        format!(
            "GET /v1/ping HTTP/1.1\r\nHost: hub\r\n{}\r\n",
            "X-A: b\r\n".repeat(200)
        ),
        "NONSENSE\r\n\r\n".to_owned(),
    ] {
        let mut connection = rig.client.connect().await.unwrap();
        let _ = connection.write(head.as_bytes()).await;
        // hyper refuses these itself, or just closes the connection.
        if let Ok(reply) = connection.reply().await {
            assert!(matches!(reply.status, 400 | 431), "{}", reply.status);
        }
        assert!(connection.closed().await);
    }
}

/// Many clients hold a connection and send almost nothing. Each loses it after
/// its time, and meanwhile the owner's phone does not notice them.
#[tokio::test]
async fn slow_clients_cost_only_themselves() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::with(state.path(), hasty()).await;
    let phone = rig.phone(1).await;
    let card = rig.origin.ask(1, "git push").await;

    let mut silent = Vec::new();
    let mut slow = Vec::new();
    for _ in 0..25 {
        silent.push(TcpStream::connect(rig.server.address()).await.unwrap());
        let mut head = rig.client.connect().await.unwrap();
        head.write(b"GET /v1/ping HTTP/1.1\r\nHost: ")
            .await
            .unwrap();
        slow.push(head);
    }
    let mut body = rig.client.connect().await.unwrap();
    body.write(b"POST /v1/answer HTTP/1.1\r\nHost: hub\r\nContent-Length: 50\r\n\r\n{")
        .await
        .unwrap();

    let started = Instant::now();
    let answer = phone.press(&card, "c1", Level::Unlocked, 1);
    assert_eq!(phone.answer(&answer).await["result"], "applied");
    assert!(started.elapsed() < Duration::from_secs(1));

    let reply = body.reply().await.unwrap();
    assert_eq!((reply.status, reply.error().as_str()), (408, "too_slow"));
    assert!(body.closed().await);
    for tcp in &mut silent {
        let mut byte = [0];
        let end = tokio::time::timeout(Duration::from_secs(5), tcp.read(&mut byte));
        assert!(matches!(end.await.unwrap(), Ok(0) | Err(_)));
    }
    for head in &mut slow {
        assert!(head.closed().await);
    }
    assert!(started.elapsed() < Duration::from_secs(8));
}

/// A client that sends one byte now and then does not get more time.
#[tokio::test]
async fn dripping_a_request_does_not_extend_its_time() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::with(state.path(), hasty()).await;
    let mut connection = rig.client.connect().await.unwrap();
    let started = Instant::now();
    connection
        .write(b"POST /v1/answer HTTP/1.1\r\nHost: hub\r\nContent-Length: 1000\r\n\r\n")
        .await
        .unwrap();
    while started.elapsed() < Duration::from_secs(8) {
        if connection.write(b" ").await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(started.elapsed() < Duration::from_secs(8));
}

#[tokio::test]
async fn sixty_four_connections_work_at_once() {
    let state = tempfile::tempdir().unwrap();
    let rig = Rig::start(state.path()).await;
    let phone = rig.signed_in(1).await;
    let revision = phone.state().await["rev"].clone();
    let path = format!("/v1/state?since={revision}&wait=25");
    let mut polls = JoinSet::new();
    for _ in 0..64 {
        let (client, path, token) = (rig.client.clone(), path.clone(), phone.token.clone());
        polls.spawn(async move { client.get(&path, &token).await.ok() });
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(polls.try_join_next().is_none(), "all of them wait");
    let card = rig.origin.ask(1, "git push").await;
    let started = Instant::now();
    let mut count = 0;
    while let Some(news) = polls.join_next().await {
        assert_eq!(news.unwrap()["cards"][0]["question"], json!(card.question));
        count += 1;
    }
    assert_eq!(count, 64);
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// One address takes all it can get; the connection it is owed no more is
/// closed at once, and a freed one can be used again.
#[tokio::test]
async fn one_address_has_a_cap() {
    let state = tempfile::tempdir().unwrap();
    let limits = Limits {
        connections_per_address: 3,
        ..roomy()
    };
    let rig = Rig::with(state.path(), limits).await;
    let mut open = Vec::new();
    for _ in 0..3 {
        open.push(rig.client.connect().await.unwrap());
    }
    let started = Instant::now();
    assert!(rig.client.connect().await.is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
    let reply = open[0].request("GET", "/v1/ping", None, b"").await;
    assert_eq!(reply.status, 200);
    open.pop();
    for _ in 0..100 {
        if let Ok(mut connection) = rig.client.connect().await {
            let reply = connection.request("GET", "/v1/ping", None, b"").await;
            assert_eq!(reply.status, 200);
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the freed place was never given out");
}

/// A client asks for much and reads nothing. The server gives up on it.
#[tokio::test]
async fn a_reply_nobody_reads_does_not_wait_forever() {
    let state = tempfile::tempdir().unwrap();
    let limits = Limits {
        connections_per_address: 1,
        ..hasty()
    };
    let rig = Rig::with(state.path(), limits).await;
    let mut phone = Phone::new(1, rig.client.clone());
    pair_on_one_connection(&rig, &mut phone).await;
    for number in 0..40 {
        rig.origin
            .ask(number, &"echo 今日は良い天気です; ".repeat(28))
            .await;
    }
    // The only place is free again a moment after the last connection ended.
    let mut greedy = loop {
        if let Ok(connection) = rig.client.connect().await {
            break connection;
        }
    };
    let request = format!(
        "GET /v1/state HTTP/1.1\r\nHost: hub\r\nAuthorization: Bearer {}\r\n\r\n",
        phone.token
    );
    // Far more replies than the sockets between the two can hold.
    let _ = tokio::time::timeout(
        Duration::from_millis(300),
        greedy.write(request.repeat(400).as_bytes()),
    )
    .await;
    let started = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if rig.client.connect().await.is_ok() {
            break;
        }
        // Filling the sockets comes first, and takes a busy machine a while.
        assert!(started.elapsed() < Duration::from_secs(30), "still held");
    }
}

async fn pair_on_one_connection(rig: &Rig, phone: &mut Phone) {
    use http_support::device::link;
    let code = rig.server.start_pairing(None).unwrap();
    let mut connection = rig.client.connect().await.unwrap();
    let claim = phone.claim_body(&link(&code.link).0).to_string();
    let claim = connection
        .request("POST", "/v1/pair/claim", None, claim.as_bytes())
        .await
        .ok();
    phone.device = rig
        .server
        .approve(claim["code"].as_str().unwrap())
        .await
        .unwrap();
    let who = json!({ "device": phone.device }).to_string();
    let challenge = connection
        .request("POST", "/v1/session/challenge", None, who.as_bytes())
        .await
        .ok();
    let proof = phone.prove(&challenge, &phone.everyday, &[]).to_string();
    let session = connection
        .request("POST", "/v1/session", None, proof.as_bytes())
        .await
        .ok();
    phone.token = session["token"].as_str().unwrap().to_owned();
}
