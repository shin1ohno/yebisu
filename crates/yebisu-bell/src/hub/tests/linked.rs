//! What a linked host cannot do to the others, whatever it says.

use super::{
    super::budget::QUESTIONS,
    news::{asks, card},
    *,
};
use crate::clock::Clock;
use std::sync::atomic::{AtomicU64, Ordering};
use yebisu_bell_core::desk::MAX_OPEN;

/// A connection of the host that the owner let in as "studio".
async fn linked(hub: &Hub, said: OriginEvent) -> Result<mpsc::Sender<OriginEvent>> {
    let (handle, _requests) = OriginHandle::new(SATELLITE);
    let (events, receiver) = mpsc::channel(4);
    hub.attach_linked(handle, receiver, "studio".to_owned())?;
    events.send(said).await.unwrap();
    Ok(events)
}

fn asked(card: Card) -> OriginEvent {
    OriginEvent::asked(card)
}

fn named(number: u16, name: &str) -> Card {
    let mut card = card(number);
    card.host_name = name.to_owned();
    card.digest = card.compute_digest();
    card
}

#[tokio::test]
async fn it_is_shown_under_the_owner_s_name_for_it() {
    let bench = bench();
    let mut cards = asks(vec![card(1), named(2, "hub")]);
    let OriginEvent::Snapshot { name, .. } = &mut cards else {
        panic!("{cards:?}");
    };
    *name = "hub".to_owned();
    let events = linked(&bench.hub, cards).await.unwrap();
    events.send(asked(named(3, "hub"))).await.unwrap();
    events.send(asked(card(4))).await.unwrap();
    let mut state = bench.hub.state();
    let state = state.wait_for(|state| state.cards.len() == 2);
    let state = state.await.unwrap();
    assert_eq!(state.hosts[0].name, "studio");
    let shown: Vec<QuestionId> = state.cards.iter().map(|card| card.question).collect();
    assert_eq!(shown, [card(1).question, card(4).question]);
}

/// The push side has to know that nobody needs to hear of it a second time.
#[tokio::test]
async fn it_says_which_question_another_one_repeats() {
    let mut bench = bench();
    let events = linked(&bench.hub, asks(Vec::new())).await.unwrap();
    let again = OriginEvent::Asked {
        card: Box::new(card(2)),
        held_ms: 0,
        repeats: Some(card(1).question),
    };
    // As it travels over the link, also from a host that does not know the word.
    let again = serde_json::to_vec(&again).unwrap();
    events
        .send(serde_json::from_slice(&again).unwrap())
        .await
        .unwrap();
    let plain = serde_json::to_value(asked(card(3))).unwrap();
    assert!(plain["asked"].get("repeats").is_none());
    events
        .send(serde_json::from_value(plain).unwrap())
        .await
        .unwrap();
    let mut told = Vec::new();
    while told.len() < 2 {
        if let Some(HubEvent::Asked { repeats, .. }) = bench.events.recv().await {
            told.push(repeats);
        }
    }
    assert_eq!(told, [Some(card(1).question), None]);
}

/// The devices hear of every question, and lines about each are written.
#[tokio::test]
async fn it_may_not_ask_without_end() {
    let mut bench = bench();
    let events = linked(&bench.hub, asks(Vec::new())).await.unwrap();
    let hub = bench.hub.clone();
    let asking = tokio::spawn(async move {
        for number in 0..u16::MAX {
            let end = OriginEvent::Closed {
                question: card(number).question,
                reason: Closed::Withdrawn,
                by: None,
                started: false,
            };
            for event in [asked(card(number)), end] {
                if events.send(event).await.is_err() {
                    return number;
                }
            }
        }
        u16::MAX
    });
    let mut heard = 0;
    while !hub.is_out(&SATELLITE) || !bench.events.is_empty() {
        let next = tokio::time::timeout(Duration::from_millis(200), bench.events.recv());
        if let Ok(Some(HubEvent::Asked { .. })) = next.await {
            heard += 1;
        }
    }
    let count = u64::from(asking.await.unwrap());
    assert!((QUESTIONS.at_once..QUESTIONS.at_once + 8).contains(&count));
    // It earns a few more while it asks.
    assert!((QUESTIONS.at_once..QUESTIONS.at_once + 3).contains(&heard));
    assert!(linked(&hub, asks(Vec::new())).await.is_err());
}

/// The same with a new list on every connection.
#[tokio::test]
async fn a_new_list_counts_as_questions_but_the_same_one_does_not() {
    let bench = bench();
    let per_list = u16::try_from(MAX_OPEN).unwrap();
    let list = |from: u16| asks((from..from + per_list).map(card).collect());
    let mut events = bench.events;
    tokio::spawn(async move { while events.recv().await.is_some() {} });
    for _ in 0..20 {
        let events = linked(&bench.hub, list(0)).await.unwrap();
        settle().await;
        assert!(!events.is_closed());
    }
    let lists = QUESTIONS.at_once / u64::from(per_list);
    for number in 1..=lists {
        let from = per_list * u16::try_from(number).unwrap();
        let events = linked(&bench.hub, list(from)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(events.is_closed(), number == lists, "{number}");
    }
}

/// A host says when its questions were asked. It cannot be before all others or
/// after them that way.
#[tokio::test]
async fn times_that_cannot_be_do_not_come_first_or_last() {
    let bench = bench();
    let now = SystemClock::shared().wall_ms();
    let at = |number: u16, asked_ms: u64| {
        let mut card = card(number);
        (card.asked_ms, card.expires_ms) = (asked_ms, u64::MAX >> 12);
        card.digest = card.compute_digest();
        card
    };
    let hour = 3_600_000;
    let first = asks(vec![
        at(1, 4_000_000_000_000),
        at(2, now - 24 * hour),
        at(3, 1),
        at(4, now - 6 * 24 * hour),
    ]);
    let events = linked(&bench.hub, first).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    events.send(asked(at(5, now + 5))).await.unwrap();
    let mut state = bench.hub.state();
    let state = state.wait_for(|state| state.cards.len() == 5);
    let cards = state.await.unwrap().cards.clone();
    let order: Vec<u8> = cards
        .iter()
        .map(|card| card.question.as_bytes()[1])
        .collect();
    // The third is taken as asked a week ago, which is as long as any can live.
    assert_eq!(order, [3, 4, 2, 1, 5]);
}

/// The wall clock and the other one, in milliseconds.
#[derive(Default)]
struct Hands(AtomicU64, AtomicU64);

impl Clock for Hands {
    fn wall_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn mono_ms(&self) -> u64 {
        self.1.load(Ordering::Relaxed)
    }
}

/// Somebody corrects a clock that was a day ahead, or NTP does.
#[tokio::test]
async fn it_stays_out_for_ten_minutes_by_any_clock() {
    const DAY: u64 = 24 * 60 * 60 * 1_000;
    const MINUTE: u64 = 60 * 1_000;
    let hands = Arc::new(Hands::default());
    hands.0.store(100 * DAY, Ordering::Relaxed);
    let (_roster, receiver) = watch::channel(Arc::default());
    let record = Arc::new(Lines::default());
    let (hub, _events) = Hub::new(HOST, receiver, record, hands.clone());
    let _asks = linked(&hub, asks(Vec::new())).await.unwrap();
    hub.put_out(&SATELLITE);
    hands.0.store(99 * DAY, Ordering::Relaxed);
    assert!(hub.is_out(&SATELLITE));
    for hand in [&hands.0, &hands.1] {
        hand.fetch_add(9 * MINUTE, Ordering::Relaxed);
    }
    assert!(hub.is_out(&SATELLITE) && linked(&hub, asks(Vec::new())).await.is_err());
    for hand in [&hands.0, &hands.1] {
        hand.fetch_add(MINUTE, Ordering::Relaxed);
    }
    assert!(!hub.is_out(&SATELLITE) && linked(&hub, asks(Vec::new())).await.is_ok());
}
