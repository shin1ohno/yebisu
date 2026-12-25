#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::{clock::SystemClock, origin::OriginRequest};
use p256::ecdsa::SigningKey;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
use yebisu_bell_core::{
    answer::{Answer, PartAnswer},
    desk::Outcome,
    fleet::Agent,
    id::{Digest, Epoch, PushId},
    record::Seen,
    trust::{DeviceKeys, Level, PublicKey, sign},
};

mod answers;
mod linked;
mod news;

const HOST: HostId = HostId::from_bytes([7; 32]);
const SATELLITE: HostId = HostId::from_bytes([8; 32]);
const DEVICE: DeviceId = DeviceId::from_bytes([1; 16]);

/// Keeps what is written, unless it is told to fail.
#[derive(Default)]
struct Lines {
    written: Mutex<Vec<Event>>,
    full: AtomicBool,
    /// Fail for decisions only.
    undecided: AtomicBool,
}

impl Lines {
    fn all(&self) -> Vec<Event> {
        lock(&self.written).clone()
    }
}

impl HubRecord for Lines {
    fn write(&self, events: Vec<Event>) -> Written<'_> {
        Box::pin(async move {
            tokio::task::yield_now().await;
            let decision = |line: &Event| matches!(line, Event::AnswerDecided { .. });
            if self.full.load(Ordering::SeqCst)
                || self.undecided.load(Ordering::SeqCst) && events.iter().any(decision)
            {
                return Err(Error::Stopped("the record"));
            }
            lock(&self.written).extend(events);
            Ok(())
        })
    }
}

fn key() -> SigningKey {
    SigningKey::from_slice(&[3; 32]).unwrap()
}

struct Bench {
    hub: Hub,
    events: mpsc::Receiver<HubEvent>,
    record: Arc<Lines>,
    _roster: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
}

fn bench() -> Bench {
    let point = key().verifying_key().to_sec1_point(false);
    let keys = DeviceKeys {
        everyday: PublicKey::from_point(point.as_bytes()).unwrap(),
        presence: None,
    };
    let (roster, receiver) = watch::channel(Arc::new(HashMap::from([(DEVICE, keys)])));
    let record = Arc::new(Lines::default());
    let (hub, events) = Hub::new(HOST, receiver, record.clone(), SystemClock::shared());
    Bench {
        hub,
        events,
        record,
        _roster: roster,
    }
}

fn answer(number: u8) -> Answer {
    answer_to(HOST, number)
}

fn answer_to(host: HostId, number: u8) -> Answer {
    let mut answer = Answer {
        v: 1,
        device: DEVICE,
        level: Level::Locked,
        question: QuestionId::from_bytes([number; 16]),
        host,
        digest: Digest::from_bytes([2; 32]),
        answers: vec![PartAnswer {
            choices: vec!["c1".to_owned()],
            text: None,
        }],
        reply: None,
        request: RequestId::from_bytes([number; 16]),
        sent_ms: 1,
        surface: "watch".to_owned(),
        signature: String::new(),
    };
    answer.signature = sign(&key(), &answer.signed_bytes());
    answer
}

/// Lets the tasks that can go on do so.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

fn snapshot(name: &str, agents: Vec<Agent>) -> OriginEvent {
    OriginEvent::Snapshot {
        name: name.to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        cards: Vec::new(),
        agents,
    }
}

#[tokio::test(start_paused = true)]
async fn an_origin_that_says_nothing_does_not_hold_a_request() {
    let bench = bench();
    let (handle, _requests) = OriginHandle::new(HOST);
    let (events, receiver) = mpsc::channel(4);
    bench.hub.attach(handle, receiver).unwrap();
    let agent = Agent {
        id: "a1".to_owned(),
        name: "claude\u{202e}".to_owned(),
        place: "a\nb".to_owned(),
        state: yebisu_bell_core::fleet::AgentState::Idle,
        since_ms: 0,
        questions: Vec::new(),
        terminal: true,
    };
    let mut state = bench.hub.state();
    events
        .send(snapshot("pro\u{0}dev", vec![agent]))
        .await
        .unwrap();
    state.changed().await.unwrap();
    {
        let state = state.borrow();
        assert_eq!(state.hosts[0].name, "pro\u{fffd}dev");
        assert_eq!(state.hosts[0].agents[0].name, "claude\u{fffd}");
        assert_eq!(state.hosts[0].agents[0].place, "a b");
    }
    let screen = bench.hub.screen("a1", None, None, Duration::from_secs(25));
    assert!(matches!(screen.await, Err(Error::Undecided)));
}

/// A reconnect replaces the old connection; what the old one still says, and
/// its end, no longer count.
#[tokio::test]
async fn the_newest_connection_of_a_host_is_the_only_one() {
    let bench = bench();
    let (old_handle, _old_requests) = OriginHandle::new(HOST);
    let (old, receiver) = mpsc::channel(4);
    bench.hub.attach(old_handle, receiver).unwrap();
    let mut state = bench.hub.state();
    old.send(snapshot("old", Vec::new())).await.unwrap();
    state
        .wait_for(|state| !state.hosts.is_empty())
        .await
        .unwrap();
    let (new_handle, _new_requests) = OriginHandle::new(HOST);
    let (new, receiver) = mpsc::channel(4);
    bench.hub.attach(new_handle, receiver).unwrap();
    new.send(snapshot("new", Vec::new())).await.unwrap();
    state
        .wait_for(|state| state.hosts[0].name == "new")
        .await
        .unwrap();
    let _ = old.send(snapshot("old", Vec::new())).await;
    old.closed().await;
    assert_eq!(state.borrow_and_update().hosts[0].name, "new");
    assert!(state.borrow().hosts[0].reachable);
    drop(new);
    state
        .wait_for(|state| !state.hosts[0].reachable)
        .await
        .unwrap();
    bench.hub.detach(&HOST);
    assert!(state.borrow().hosts.is_empty());
}

/// Nothing new was reported, so no device is woken.
#[tokio::test]
async fn the_same_news_twice_is_one_revision() {
    let mut bench = bench();
    let (handle, _requests) = OriginHandle::new(HOST);
    let (events, receiver) = mpsc::channel(4);
    bench.hub.attach(handle, receiver).unwrap();
    for _ in 0..3 {
        events.send(snapshot("pro-dev", Vec::new())).await.unwrap();
    }
    let first = bench.hub.state().borrow().rev;
    drop(events);
    let mut state = bench.hub.state();
    state
        .wait_for(|state| state.hosts.first().is_some_and(|host| !host.reachable))
        .await
        .unwrap();
    assert!(state.borrow().rev <= first + 2);
    assert!(bench.events.try_recv().is_err());
}

#[tokio::test]
async fn hosts_are_limited() {
    let bench = bench();
    let mut kept = Vec::new();
    for number in 0..=32u8 {
        let (handle, requests) = OriginHandle::new(HostId::from_bytes([number; 32]));
        let (events, receiver) = mpsc::channel(1);
        let attached = bench.hub.attach(handle, receiver);
        assert_eq!(attached.is_ok(), number < 32);
        kept.push((requests, events));
    }
}

/// Fails its first call, and only when it is told to go on.
#[derive(Default)]
struct Stuck {
    calls: Mutex<Vec<usize>>,
    go: tokio::sync::Notify,
}

impl HubRecord for Stuck {
    fn write(&self, events: Vec<Event>) -> Written<'_> {
        let first = {
            let mut calls = lock(&self.calls);
            calls.push(events.len());
            calls.len() == 1
        };
        Box::pin(async move {
            if first {
                self.go.notified().await;
                return Err(Error::Stopped("the record"));
            }
            Ok(())
        })
    }
}

/// The device sends a batch again while the first try is still being written.
/// It must not be told that the receipts are safe when they are not.
#[tokio::test]
async fn a_repeated_batch_waits_for_the_first_one() {
    let record = Arc::new(Stuck::default());
    let (_sender, roster) = watch::channel(Arc::default());
    let (hub, _events) = Hub::new(HOST, roster, record.clone(), SystemClock::shared());
    let receipt = Event::Receipt {
        push: PushId::from_bytes([1; 16]),
        question: None,
        device: DEVICE,
        seen: Seen::Received,
        device_ms: 1,
        offset_ms: 0,
        error_ms: 0,
        opened: false,
        surface: "phone".to_owned(),
    };
    let send = |receipts: Vec<Event>| {
        let hub = hub.clone();
        tokio::spawn(async move { hub.receipts(DEVICE, receipts).await })
    };
    let first = send(vec![receipt.clone()]);
    while lock(&record.calls).is_empty() {
        tokio::task::yield_now().await;
    }
    let second = send(vec![receipt.clone(), receipt.clone()]);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(!second.is_finished());
    record.go.notify_one();
    assert!(first.await.unwrap().is_err());
    second.await.unwrap().unwrap();
    send(vec![receipt]).await.unwrap().unwrap();
    assert_eq!(
        *lock(&record.calls),
        [1, 1],
        "written once, after the failure"
    );
}

#[test]
fn the_memory_for_receipts_is_bounded() {
    let mut receipts = Receipts::default();
    for number in 0..20_000u32 {
        let mut push = [0; 16];
        push[..4].copy_from_slice(&number.to_be_bytes());
        receipts.remember((DEVICE, PushId::from_bytes(push), Seen::Shown));
        receipts.remember((DEVICE, PushId::from_bytes(push), Seen::Shown));
    }
    assert_eq!(receipts.len(), 16_384);
}
