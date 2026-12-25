#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Free streams, streams that Apple refuses, and pushes called back before they
//! have left.

#[allow(dead_code)] // The planner's tests use the rest.
mod apns_support;

use apns_support::{
    gate::{Gate, MANY},
    *,
};
use std::{
    future::pending,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    task::JoinSet,
};
use yebisu_bell::apns::{Cause, Host, Priority, Push, PushType, Reply, Sender, Timing, Verdict};
use yebisu_bell_core::{id::PushId, record::PushStatus};

const NOW_S: u64 = 1_798_104_297;
const LONG: Duration = Duration::from_secs(20);

fn patient() -> Timing {
    Timing {
        attempt: LONG,
        ..quick()
    }
}

async fn send_until(sender: &Sender, limit: Duration, stop: impl Future<Output = ()>) -> Reply {
    let push = Push {
        id: PushId::from_bytes([0xab; 16]),
        body: b"{}".to_vec(),
        push_type: PushType::Alert,
        priority: Priority::Now,
        collapse_id: None,
        expires_s: NOW_S + 60,
    };
    sender
        .attempt(Host::Production, &token(1), &push, NOW_S, limit, stop)
        .await
}

async fn send(sender: &Sender) -> Reply {
    send_until(sender, LONG, pending()).await
}

/// The first push goes alone, as Apple demands, and then as many as it allows.
#[tokio::test]
async fn a_new_connection_carries_one_push_and_then_many() {
    // More than there are streams, so they are used again.
    const PUSHES: usize = 150;
    let apple = Apple::start(|_| slow(300)).await;
    let gate = Gate::before(apple.address).await;
    let sender = Arc::new(sender_to(gate.address, patient()));
    let mut sending = JoinSet::new();
    for _ in 0..PUSHES {
        let sender = sender.clone();
        sending.spawn(async move { send(&sender).await.verdict });
    }
    for verdict in sending.join_all().await {
        assert_eq!(verdict, Verdict::Accepted);
    }
    assert_eq!(gate.too_many(), 0);
    assert_eq!(apple.connections(), 1);
    let seen = apple.seen();
    assert_eq!(seen.len(), PUSHES, "each once");
    assert!(seen[1].at - seen[0].at >= Duration::from_millis(290));
    // One after the other would take 45 seconds.
    assert!(seen[PUSHES - 1].at - seen[1].at < Duration::from_secs(8));
    assert!(apple.most_under_way() <= usize::try_from(MANY).unwrap());
}

#[tokio::test]
async fn a_refused_stream_costs_neither_the_attempt_nor_the_connection() {
    let mut refusals = 3;
    let apple = Apple::start(move |_| {
        if refusals == 0 {
            return ok();
        }
        refusals -= 1;
        Act::Refuse
    })
    .await;
    let sender = sender_to(apple.address, quick());
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!((apple.seen().len(), apple.connections()), (4, 1));
}

/// The time can end while Apple still looks at the last try, and then nobody can
/// know. In between two tries it is certain, and most of the time is in between.
#[tokio::test]
async fn a_push_that_is_always_refused_has_certainly_not_arrived() {
    let mut certain = 0;
    for _ in 0..5 {
        let apple = Apple::start(|_| Act::Refuse).await;
        let sender = sender_to(apple.address, quick());
        let began = Instant::now();
        let reply = send_until(&sender, Duration::from_millis(600), pending()).await;
        assert!(began.elapsed() < Duration::from_secs(3));
        assert!(reply.may_repeat());
        if reply.verdict == Verdict::Unreachable(Cause::Connect) {
            assert_eq!(reply.reason.as_deref(), Some("busy"));
            assert!(!reply.may_have_arrived());
            certain += 1;
        } else {
            assert_eq!(reply.verdict, Verdict::Unreachable(Cause::Silent));
            assert!(reply.may_have_arrived());
        }
        // Offered with a pause in between, and never on another connection.
        assert!((2..=13).contains(&apple.seen().len()));
        assert_eq!(apple.connections(), 1);
    }
    assert!(certain > 0);
}

/// Apple closes a connection now and then, and names the last stream it looked
/// at. The first connection here says that it looked at none.
#[tokio::test]
async fn a_push_that_the_farewell_leaves_out_goes_to_the_next_connection_at_once() {
    let apple = Apple::start(|_| ok()).await;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let behind = apple.address;
    tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        let settings = [0, 0, 0, 4, 0, 0, 0, 0, 0];
        first.write_all(&settings).await.unwrap();
        // More than the greeting of a client: the request has come.
        let mut read = 0;
        while read < 200 {
            read += first.read(&mut [0; 1_024]).await.unwrap();
        }
        let farewell = [[0, 0, 8, 7, 0, 0, 0, 0, 0].as_slice(), [0; 8].as_slice()];
        first.write_all(&farewell.concat()).await.unwrap();
        let (mut near, _) = listener.accept().await.unwrap();
        let mut far = TcpStream::connect(behind).await.unwrap();
        let _ = tokio::io::copy_bidirectional(&mut near, &mut far).await;
    });
    let sender = sender_to(address, quick());
    let began = Instant::now();
    let reply = send(&sender).await;
    assert_eq!(reply.verdict, Verdict::Accepted, "{reply:?}");
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(apple.seen().len(), 1);
}

#[tokio::test]
async fn a_push_is_called_back_while_it_waits_for_a_stream_and_not_later() {
    let apple = Apple::start(|_| slow(500)).await;
    // The limit stays at one until the first answer.
    let gate = Gate::before(apple.address).await;
    let sender = Arc::new(sender_to(gate.address, patient()));
    let first = tokio::spawn({
        let sender = sender.clone();
        // Closes right after it has left, which changes nothing.
        async move { send_until(&sender, LONG, rest(200)).await }
    });
    apple.count(1).await;
    let began = Instant::now();
    let second = send_until(&sender, LONG, rest(50)).await;
    assert!(began.elapsed() < Duration::from_millis(400));
    assert_eq!(second.verdict, Verdict::Skipped);
    assert_eq!(second.reason.as_deref(), Some("closed"));
    assert_eq!(second.status(), PushStatus::Skipped);
    assert!(!second.may_have_arrived() && !second.may_work_later());
    assert_eq!(first.await.unwrap().verdict, Verdict::Accepted);
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!(apple.seen().len(), 2);
}

/// A server whose line of new connections is full lets a client wait, like a
/// route that goes nowhere. Only Linux does that: macOS refuses the connection at
/// once, so there is nothing to call back. The code under test is the same.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_push_is_called_back_while_the_connection_opens() {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.bind(([127, 0, 0, 1], 0).into()).unwrap();
    let listener = socket.listen(1).unwrap();
    let address = listener.local_addr().unwrap();
    let mut waiting = Vec::new();
    while let Ok(Ok(tcp)) =
        tokio::time::timeout(Duration::from_millis(300), TcpStream::connect(address)).await
    {
        waiting.push(tcp);
        assert!(waiting.len() < 5_000, "this system has no limit");
    }
    let sender = sender_to(address, patient());
    let began = Instant::now();
    let reply = send_until(&sender, LONG, rest(200)).await;
    assert_eq!(reply.verdict, Verdict::Skipped);
    assert!(began.elapsed() < Duration::from_secs(2));
    // Nobody calls this one back.
    let reply = send_until(&sender, Duration::from_millis(200), pending()).await;
    assert_eq!(reply.verdict, Verdict::Unreachable(Cause::Connect));
    assert_eq!(reply.reason.as_deref(), Some("timeout"));
}

/// The push that waits in line behind one that Apple never answers must not go
/// down with that connection.
#[tokio::test]
async fn a_push_in_line_moves_on_when_the_connection_is_given_up() {
    let mut first = true;
    let apple = Apple::start(move |_| {
        if std::mem::take(&mut first) {
            Act::Silence
        } else {
            ok()
        }
    })
    .await;
    let gate = Gate::before(apple.address).await;
    let sender = Arc::new(sender_to(gate.address, patient()));
    let silent = tokio::spawn({
        let sender = sender.clone();
        async move { send_until(&sender, Duration::from_millis(500), pending()).await }
    });
    apple.count(1).await;
    let began = Instant::now();
    let reply = send(&sender).await;
    assert_eq!(reply.verdict, Verdict::Accepted);
    assert!(began.elapsed() < Duration::from_secs(3));
    let silent = silent.await.unwrap();
    assert_eq!(silent.verdict, Verdict::Unreachable(Cause::Silent));
    assert_eq!((apple.connections(), apple.seen().len()), (2, 2));
}
