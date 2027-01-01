#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Closing any Codex terminal ends all open questions of Codex on its host, and
//! they come back seconds later under other numbers. Nobody is alerted twice.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use push_support::*;
use std::{sync::Arc, time::Duration};
use yebisu_bell_core::{
    card::{Card, Reply},
    desk::Closed,
    id::HostId,
    record::PushStatus,
};

/// Like [`card`], for the terminal only.
fn mute(number: u16) -> Arc<Card> {
    let mut card = (*card(number)).clone();
    card.reply = Reply::None;
    Arc::new(card)
}

async fn withdraw(hub: &Hub, number: u16) {
    let reason = Closed::Withdrawn;
    hub.pushes.closed(question(number), reason).await.unwrap();
}

async fn again(hub: &Hub, card: Arc<Card>, earlier: u16) {
    let earlier = question(earlier);
    let sent = hub.pushes.asked_again(card, Duration::ZERO, earlier).await;
    sent.unwrap();
}

/// What Apple was asked to deliver to device 1 so far.
fn kinds(apple: &Apple, count: usize) -> Vec<String> {
    let seen = apple.seen();
    let own = seen.iter().filter(|push| push.token == hex_token(1));
    let kinds: Vec<_> = own.map(|push| push.text("type").to_owned()).collect();
    assert_eq!(kinds.len(), count, "{kinds:?}");
    kinds
}

#[tokio::test]
async fn closed_terminals_ring_for_no_question_twice() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of(vec![device(1), device(2)]).start(&apple);
    for number in 1..=5 {
        hub.ask(number).await;
    }
    apple.count(10).await;
    // Three terminals are closed, and every question ends and comes back.
    for round in 0..3 {
        for number in 1..=5 {
            withdraw(&hub, round * 10 + number).await;
        }
        for number in 1..=5 {
            let new = card((round + 1) * 10 + number);
            again(&hub, new, round * 10 + number).await;
        }
        apple.count(10 + 20 * (usize::from(round) + 1)).await;
    }
    let kinds = kinds(&apple, 35);
    let of = |kind: &str| kinds.iter().filter(|one| *one == kind).count();
    assert_eq!((of("ask"), of("gone"), of("ask_again")), (5, 15, 15));
}

/// Until it is known who shows it, only the terminal can answer. That is in the
/// app and in the activity, and no notice says it. Minutes may lie in between.
#[tokio::test]
async fn it_stays_silent_over_a_time_without_answers() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    withdraw(&hub, 1).await;
    apple.count(2).await;
    rest(5_200).await;
    again(&hub, mute(2), 1).await;
    hub.record.until(|attempts| attempts.len() == 3).await;
    let skipped = &hub.record.about(question(2))[0];
    assert_eq!((skipped.attempt, skipped.status), (0, PushStatus::Skipped));
    assert_eq!(skipped.reason.as_deref(), Some("replaces"));
    withdraw(&hub, 2).await;
    again(&hub, card(3), 2).await;
    apple.count(3).await;
    assert_eq!(kinds(&apple, 3), ["ask", "gone", "ask_again"]);
}

/// Silence is only for who was alerted.
#[tokio::test]
async fn whoever_has_not_heard_of_it_is_alerted() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of(vec![device(2)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    hub.devices.send_replace(vec![device(1), device(2)].into());
    rest(100).await;
    withdraw(&hub, 1).await;
    apple.count(2).await;
    again(&hub, card(2), 1).await;
    apple.count(4).await;
    assert_eq!(kinds(&apple, 1), ["ask"]);
    // Nobody knows the earlier one, for example after a restart; or it is another
    // host that says so.
    again(&hub, card(3), 77).await;
    apple.count(6).await;
    withdraw(&hub, 3).await;
    apple.count(8).await;
    let mut other = (*card(4)).clone();
    other.host = HostId::from_bytes([7; 32]);
    again(&hub, Arc::new(other), 3).await;
    apple.count(10).await;
    assert_eq!(kinds(&apple, 4), ["ask", "ask", "gone", "ask"]);
}
