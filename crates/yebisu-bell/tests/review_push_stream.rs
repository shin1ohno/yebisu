#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the kept connection against Apple's documented rule: "when using
//! an authentication token, APNs allows only one stream until you post a
//! request with a valid authentication token" (Sending notification requests to
//! APNs). HTTP/2 refuses a stream above the limit, unprocessed.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use http_body_util::{BodyExt as _, Full};
use hyper::{Response, body::Bytes, server::conn::http2, service::service_fn};
use hyper_util::rt::{TokioExecutor, TokioIo};
use push_support::*;
use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
};
use yebisu_bell::{
    apns::{Endpoint, Sender},
    push::{self, Running},
};

/// One processed push.
#[derive(Clone, Debug)]
struct Taken {
    at: Instant,
    kind: String,
    question: String,
}

/// Processes one stream at a time on every connection. The real one allows more
/// after the first; this one does not, which only a second burst would notice.
struct Strict {
    address: SocketAddr,
    connections: Arc<AtomicUsize>,
    taken: Arc<Mutex<Vec<Taken>>>,
}

impl Strict {
    async fn start(answer_after: Duration) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let taken: Arc<Mutex<Vec<Taken>>> = Arc::default();
        let (counted, kept) = (connections.clone(), taken.clone());
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                let kept = kept.clone();
                let service = service_fn(move |request: hyper::Request<_>| {
                    let kept = kept.clone();
                    async move {
                        let body: hyper::body::Incoming = request.into_body();
                        let body = body.collect().await.unwrap().to_bytes();
                        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                        let text = |field: &str| body[field].as_str().unwrap().to_owned();
                        kept.lock().unwrap().push(Taken {
                            at: Instant::now(),
                            kind: text("type"),
                            question: text("question"),
                        });
                        tokio::time::sleep(answer_after).await;
                        Ok::<_, Infallible>(Response::new(Full::<Bytes>::default()))
                    }
                });
                tokio::spawn(
                    http2::Builder::new(TokioExecutor::new())
                        .max_concurrent_streams(1)
                        .serve_connection(TokioIo::new(tcp), service),
                );
            }
        });
        Self {
            address,
            connections,
            taken,
        }
    }

    fn taken(&self) -> Vec<Taken> {
        self.taken.lock().unwrap().clone()
    }
}

/// Carries everything `delay` later, in both directions, like a real distance.
async fn far_away(target: SocketAddr, delay: Duration) -> SocketAddr {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((near, _)) = listener.accept().await {
            let far = TcpStream::connect(target).await.unwrap();
            let (near_in, near_out) = near.into_split();
            let (far_in, far_out) = far.into_split();
            tokio::spawn(carry(near_in, far_out, delay));
            tokio::spawn(carry(far_in, near_out, delay));
        }
    });
    address
}

async fn carry(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    delay: Duration,
) {
    let (queue, mut queued) = tokio::sync::mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    tokio::spawn(async move {
        while let Some((due, bytes)) = queued.recv().await {
            tokio::time::sleep_until(due.into()).await;
            if to.write_all(&bytes).await.is_err() {
                return;
            }
        }
    });
    let mut buffer = vec![0; 16 * 1_024];
    while let Ok(length @ 1..) = from.read(&mut buffer).await {
        let due = Instant::now() + delay;
        if queue.send((due, buffer[..length].to_vec())).is_err() {
            return;
        }
    }
}

/// The planner against any address. The device list lives as long as the sender.
fn start(setup: Setup, address: SocketAddr) -> (Running, impl Sized) {
    let (devices, list) = tokio::sync::watch::channel(Arc::new(setup.devices));
    let endpoint = Endpoint::trial(&format!("http://{address}")).unwrap();
    let sender = Sender::new(config(throwaway_key()), endpoint, setup.timing).unwrap();
    let running = push::start(
        Arc::new(sender),
        setup.record,
        setup.bodies,
        setup.clock,
        list,
        setup.pace,
    );
    (running, devices)
}

struct Told {
    times: Vec<Duration>,
    connections: usize,
}

/// Asks `questions` at once on a connection that has not carried anything yet,
/// with the real limits, and waits until every device was told.
async fn first_questions(devices: u8, questions: u16) -> Told {
    let apple = Strict::start(Duration::from_millis(20)).await;
    let near = far_away(apple.address, Duration::from_millis(50)).await;
    let mut setup = Setup::of((1..=devices).map(device).collect());
    setup.pace = push::Pace::default();
    let record = setup.record.clone();
    let (hub, _devices) = start(setup, near);
    let began = Instant::now();
    for number in 1..=questions {
        hub.pushes.asked(card(number)).await.unwrap();
    }
    let all = usize::from(devices) * usize::from(questions);
    let taken = eventually(|| {
        let taken = apple.taken();
        (taken.len() >= all).then_some(taken)
    })
    .await;
    for attempt in record.attempts() {
        println!(
            "{:?} attempt {} {:?} {:?}",
            attempt.question, attempt.attempt, attempt.status, attempt.reason
        );
    }
    Told {
        times: taken.iter().map(|push| push.at - began).collect(),
        connections: apple.connections.load(Ordering::SeqCst),
    }
}

/// The usual case: one question to a phone and a tablet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_question_to_two_devices_survives_a_new_connection() {
    let told = first_questions(2, 1).await;
    println!("{:?} over {} connections", told.times, told.connections);
    assert!(told.times.iter().all(|time| *time < Duration::from_secs(5)));
}

/// One after the other over one connection, eight pushes take about a second.
/// Instead every refused stream costs its push an attempt and all others the
/// connection, and the next one again allows a single stream. One question to
/// four devices is enough for a push that comes after sixteen seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: refused streams cost the connection and all attempts"]
async fn the_first_questions_on_a_new_connection_arrive_in_seconds() {
    let told = first_questions(4, 2).await;
    println!("{:?} over {} connections", told.times, told.connections);
    let last = told.times.iter().max().unwrap();
    assert!(
        *last < Duration::from_secs(5),
        "the last one after {last:?}"
    );
}

/// A push that waits for a free stream has not left this host. When its question
/// ends, nothing must be sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: a question that ended before its request left is still told"]
async fn a_question_that_ended_before_its_request_left_is_not_told() {
    let apple = Strict::start(Duration::from_millis(1_000)).await;
    let (hub, _devices) = start(Setup::of(vec![device(1)]), apple.address);
    hub.pushes.asked(card(1)).await.unwrap();
    eventually(|| (!apple.taken().is_empty()).then_some(())).await;
    // The limit is known by now, so this one waits inside the client.
    rest(200).await;
    hub.pushes.asked(card(2)).await.unwrap();
    rest(200).await;
    assert_eq!(apple.taken().len(), 1);
    let ended = Instant::now();
    let reason = yebisu_bell_core::desk::Closed::AnsweredAtTerminal;
    hub.pushes.closed(question(2), reason).await.unwrap();
    rest(2_500).await;
    let late: Vec<_> = apple
        .taken()
        .into_iter()
        .filter(|push| push.kind == "ask" && push.question == question(2).to_string())
        .map(|push| push.at.saturating_duration_since(ended))
        .collect();
    assert!(late.is_empty(), "asked {late:?} after its end");
}
