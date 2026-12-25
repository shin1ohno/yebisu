//! What the hub tells of questions and links, in which order.

use super::*;
use std::sync::atomic::AtomicUsize;
use yebisu_bell_core::{
    ask::{Ask, Stamp},
    card::{Kind, Reply},
};

pub(super) fn card(number: u16) -> Card {
    let mut question = [0; 16];
    question[..2].copy_from_slice(&number.to_be_bytes());
    Ask {
        agent: "claude".to_owned(),
        place: "yebisu".to_owned(),
        kind: Kind::Text,
        title: "Claude".to_owned(),
        body: "What next?".to_owned(),
        parts: Vec::new(),
        reply: Reply::Unlocked,
        evidence: "What next?".to_owned(),
    }
    .into_card(Stamp {
        question: QuestionId::from_bytes(question),
        host: SATELLITE,
        host_name: "studio",
        asked_ms: 1,
        expires_ms: 2,
    })
    .unwrap()
}

pub(super) fn asks(cards: Vec<Card>) -> OriginEvent {
    OriginEvent::Snapshot {
        name: "studio".to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        cards,
        agents: Vec::new(),
    }
}

/// A connection that has said this much and is still open.
async fn connect(hub: &Hub, said: OriginEvent) -> mpsc::Sender<OriginEvent> {
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (events, receiver) = mpsc::channel(4);
    hub.attach(handle, receiver).unwrap();
    events.send(said).await.unwrap();
    events
}

/// A satellite reconnects at once, again and again, while its last connection
/// is still being heard. On four threads the two overtake each other wherever
/// they can. A question must never start after its end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_starts_before_it_ends_however_fast_links_change() {
    const ROUNDS: u16 = 1_000;
    let mut bench = bench();
    let hub = bench.hub.clone();
    let work = tokio::spawn(async move {
        for round in 0..ROUNDS {
            let old = connect(&hub, asks(vec![card(round)])).await;
            if round % 2 == 0 {
                tokio::task::yield_now().await;
            }
            let new = connect(&hub, asks(Vec::new())).await;
            drop(old);
            // The end of the round: this question replaces nothing any more.
            let last = card(ROUNDS + round);
            new.send(OriginEvent::asked(last)).await.unwrap();
            drop(new);
        }
        connect(&hub, asks(vec![card(u16::MAX)])).await
    });
    let mut told: HashMap<QuestionId, Vec<bool>> = HashMap::new();
    loop {
        match bench.events.recv().await {
            Some(HubEvent::Asked { card, .. })
                if card.question == self::card(u16::MAX).question =>
            {
                break;
            }
            Some(HubEvent::Asked { card, .. }) => told.entry(card.question).or_default().push(true),
            Some(HubEvent::Closed { question, .. }) => {
                told.entry(question).or_default().push(false);
            }
            None => panic!("the hub is gone"),
        }
    }
    let _end = work.await.unwrap();
    let second = Duration::from_secs(1);
    while let Ok(Some(HubEvent::Closed { question, .. })) =
        tokio::time::timeout(second, bench.events.recv()).await
    {
        told.entry(question).or_default().push(false);
    }
    assert!(told.len() > usize::from(ROUNDS) / 2, "{}", told.len());
    for (question, order) in told {
        assert_eq!(order, [true, false], "{question:?}");
    }
}

/// The last line about a host is what the report takes as its state.
#[tokio::test]
async fn the_lines_about_a_link_say_how_it_is_now() {
    let bench = bench();
    let up = Event::LinkUp { host: SATELLITE };
    let down = Event::LinkDown { host: SATELLITE };
    let first = connect(&bench.hub, asks(vec![card(1)])).await;
    settle().await;
    let second = connect(&bench.hub, asks(vec![card(1)])).await;
    settle().await;
    drop(first);
    settle().await;
    let mut lines = vec![up.clone(), down.clone(), up.clone()];
    assert_eq!(bench.record.all(), lines, "replaced by a new connection");
    drop(second);
    settle().await;
    lines.push(down.clone());
    assert_eq!(bench.record.all(), lines, "broken");
    let third = connect(&bench.hub, asks(vec![card(1)])).await;
    settle().await;
    lines.push(up);
    assert_eq!(bench.record.all(), lines, "back again");
    bench.hub.detach(&SATELLITE);
    bench.hub.detach(&SATELLITE);
    settle().await;
    lines.push(down);
    assert_eq!(bench.record.all(), lines, "unlinked");
    drop(third);
    // This host needs no link to itself.
    let (handle, _requests) = OriginHandle::new(HOST);
    let (events, receiver) = mpsc::channel(4);
    bench.hub.attach(handle, receiver).unwrap();
    events.send(snapshot("pro-dev", Vec::new())).await.unwrap();
    settle().await;
    drop(events);
    settle().await;
    assert_eq!(bench.record.all(), lines);
}

/// A disk that hangs holds one writer and a bounded number of lines, and no
/// news of a question.
#[tokio::test]
async fn a_hanging_record_does_not_delay_the_news() {
    let record = Arc::new(Stuck::default());
    let (_sender, roster) = watch::channel(Arc::default());
    let (hub, mut events) = Hub::new(HOST, roster, record.clone(), SystemClock::shared());
    for number in 0..700 {
        let link = connect(&hub, asks(vec![card(number)])).await;
        while !matches!(events.recv().await, Some(HubEvent::Asked { .. })) {}
        drop(link);
        settle().await;
    }
    assert_eq!(*lock(&record.calls), [1], "one writer waits");
    record.go.notify_one();
    settle().await;
    let calls = lock(&record.calls).clone();
    assert!(calls.len() == 2 && calls[1] <= 1_024, "{calls:?}");
}

/// The push side is slow. Origins wait instead of losing news or piling them up,
/// and everything arrives in the end.
#[tokio::test]
async fn a_slow_consumer_holds_the_origins_back() {
    const QUESTIONS: u16 = 3_000;
    let mut bench = bench();
    let link = connect(&bench.hub, asks(Vec::new())).await;
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = sent.clone();
    let sending = tokio::spawn(async move {
        for number in 0..QUESTIONS {
            let card = card(number);
            let closed = OriginEvent::Closed {
                question: card.question,
                reason: Closed::Expired,
                by: None,
                started: false,
            };
            link.send(OriginEvent::asked(card)).await.unwrap();
            link.send(closed).await.unwrap();
            counter.fetch_add(2, Ordering::SeqCst);
        }
    });
    let mut before = usize::MAX;
    while before != sent.load(Ordering::SeqCst) {
        before = sent.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(before < 1_100, "{before} of 6000 events");
    for number in 0..QUESTIONS {
        let asked = bench.events.recv().await;
        assert_eq!(asked, Some(HubEvent::asked(card(number))));
        let closed = bench.events.recv().await;
        assert!(matches!(closed, Some(HubEvent::Closed { .. })));
    }
    sending.await.unwrap();
}
