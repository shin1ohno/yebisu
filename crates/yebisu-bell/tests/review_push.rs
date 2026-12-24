#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the planner: questions that are lost or told although they ended.
//! Ignored tests show a finding and pass once it is fixed.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use push_support::*;
use std::time::Duration;
use yebisu_bell::apns::Host;
use yebisu_bell_core::record::PushStatus;

const BAD_TOKEN: &str = r#"{"reason":"BadDeviceToken"}"#;
const UNREGISTERED: &str = r#"{"reason":"Unregistered","timestamp":1}"#;

/// The device registers a new token while Apple still answers the push to the
/// old one. The answer is about the old token, so the question is still untold.
#[tokio::test]
#[ignore = "finding: a 410 for the replaced token puts the question to rest"]
async fn a_token_replaced_during_the_push_still_gets_the_question() {
    let apple = Apple::start(|push| {
        if push.token == hex_token(1) {
            Act::Say {
                status: 410,
                body: UNREGISTERED,
                after: Duration::from_millis(400),
            }
        } else {
            ok()
        }
    })
    .await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    let mut renewed = device(1);
    renewed.alert = Some(token(0x51));
    renewed.registered_ms = 2;
    hub.devices.send_replace(vec![renewed].into());
    rest(2_500).await;
    let told = apple
        .seen()
        .iter()
        .any(|push| push.token == hex_token(0x51) && push.is("ask"));
    assert!(told, "record: {:?}", hub.record.attempts());
}

/// The same with an answer that never comes: this one is told.
#[tokio::test]
async fn a_token_replaced_during_a_lost_push_gets_the_question() {
    let apple = Apple::start(|push| {
        if push.token == hex_token(1) {
            say(500, "")
        } else {
            ok()
        }
    })
    .await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    let mut renewed = device(1);
    renewed.alert = Some(token(0x51));
    renewed.registered_ms = 2;
    hub.devices.send_replace(vec![renewed].into());
    let seen = apple
        .until(|seen| seen.iter().any(|push| push.token == hex_token(0x51)))
        .await;
    assert!(seen.last().unwrap().is("ask"));
}

/// The device named the wrong environment, and the right one has a hiccup. One
/// 503 is what every other question survives.
#[tokio::test]
#[ignore = "finding: a bad token and one hiccup of the other environment lose the question"]
async fn a_hiccup_of_the_other_environment_does_not_lose_the_question() {
    let mut hiccup = true;
    let apple = Apple::start(move |push| {
        if push.host == PRODUCTION {
            say(400, BAD_TOKEN)
        } else if std::mem::take(&mut hiccup) {
            say(503, r#"{"reason":"ServiceUnavailable"}"#)
        } else {
            ok()
        }
    })
    .await;
    let setup = Setup::of(vec![device(1)]);
    assert_eq!(setup.devices[0].environment, Host::Production);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    rest(2_500).await;
    let attempts = hub.record.attempts();
    assert!(
        attempts
            .iter()
            .any(|attempt| attempt.status == PushStatus::Accepted),
        "{attempts:?}"
    );
}

/// Asked, lost, asked again: whatever arrived in between, the end is the last
/// word and carries the highest number.
#[tokio::test]
async fn the_end_after_several_rounds_is_newer_than_every_ask() {
    let apple = Apple::start(|push| if push.is("ask") { Act::Silence } else { ok() }).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.timing.attempt = Duration::from_millis(100);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    apple.count(5).await;
    hub.close(1).await;
    let seen = apple
        .until(|seen| seen.iter().any(|push| push.is("gone")))
        .await;
    rest(800).await;
    assert_eq!(apple.seen().len(), seen.len(), "nothing after the end");
    let number = |push: &Seen| push.body["seq"].as_u64().unwrap();
    let (end, asks) = seen.split_last().unwrap();
    assert!(asks.iter().all(|ask| number(ask) < number(end)));
    assert_eq!(shown(&seen).into_values().collect::<Vec<_>>(), ["gone"]);
}

/// The network was away. The next question gets through, so the one that waits
/// for its round, up to a minute with the real pace, could go at once.
#[tokio::test]
#[ignore = "finding: a question waits for its round although Apple answers again"]
async fn a_push_that_works_wakes_the_questions_that_wait() {
    let apple = Apple::start(|_| say(500, "")).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.pace.again = vec![Duration::from_secs(5)];
    let hub = setup.start(&apple);
    hub.ask(1).await;
    hub.record.until(|attempts| attempts.len() == 3).await;
    apple.script(|_| ok());
    hub.ask(2).await;
    apple.count(4).await;
    rest(1_500).await;
    let seen = apple.seen();
    let told: Vec<_> = seen[3..].iter().map(|push| push.text("question")).collect();
    assert!(told.contains(&question(1).to_string().as_str()), "{told:?}");
}
