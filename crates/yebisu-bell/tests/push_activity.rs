#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Live Activity beside the alerts.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use push_support::*;
use std::time::Duration;
use yebisu_bell::{
    clock::SystemClock,
    push::{PushDevice, PushNews, TokenKind},
};
use yebisu_bell_core::record::{PushPurpose, PushStatus};

fn now_ms() -> u64 {
    SystemClock::shared().wall_ms()
}

/// Shows an activity that is one minute old.
fn showing() -> PushDevice {
    PushDevice {
        activity_start: Some(token(0x11)),
        activity: running(1, now_ms() - 60_000),
        ..device(1)
    }
}

fn only(seen: &[Seen], kind: &str) -> Vec<Seen> {
    seen.iter().filter(|push| push.is(kind)).cloned().collect()
}

#[tokio::test]
async fn many_changes_become_few_quiet_updates() {
    let apple = Apple::start(|_| slow(20)).await;
    let hub = Setup::of(vec![showing()]).start(&apple);
    for working in 1..=100 {
        hub.pushes.counts(fleet(working));
        rest(10).await;
    }
    let seen = apple
        .until(|seen| seen.last().is_some_and(|push| push.body["working"] == 100))
        .await;
    // One update per 0.4 seconds; how long the changes took depends on the machine.
    let time = seen.last().unwrap().at - seen[0].at;
    let most = time.as_millis() / 400 + 2;
    assert!(seen.len() as u128 <= most, "{} in {time:?}", seen.len());
    for pair in seen.windows(2) {
        assert!(pair[0].body["seq"].as_u64() < pair[1].body["seq"].as_u64());
    }
    for push in &seen {
        assert!(push.is("update"));
        assert_eq!(push.header("apns-priority"), "5");
        assert_eq!(push.header("apns-push-type"), "liveactivity");
        assert_eq!(push.token, hex_token(0x21));
        assert!(!push.headers.contains_key("apns-collapse-id"));
    }
    // Unchanged numbers are no reason to push.
    hub.pushes.counts(fleet(100));
    rest(600).await;
    assert_eq!(apple.seen().len(), seen.len());
}

#[tokio::test]
async fn a_question_updates_the_activity_urgently_and_alerts_once() {
    let apple = Apple::start(|_| ok()).await;
    let mut setup = Setup::of(vec![showing()]);
    setup.pace.activity_gap = Duration::from_millis(500);
    setup.pace.activity_every = Duration::from_secs(20);
    let hub = setup.start(&apple);
    hub.pushes.counts(fleet(1));
    apple.count(1).await;
    hub.ask(1).await;
    let seen = apple.count(3).await;
    let ask = &only(&seen, "ask")[0];
    let update = &only(&seen[1..], "update")[0];
    assert_eq!(update.header("apns-priority"), "10");
    assert_eq!(update.body["question"], ask.body["question"]);
    assert_eq!(update.body["open"], 1);
    // A newer question does not take the place of the one on the screen.
    hub.ask(2).await;
    let seen = apple.count(5).await;
    let update = only(&seen, "update").pop().unwrap();
    assert_eq!(update.text("question"), question(1).to_string());
    assert_eq!(update.body["open"], 2);
    // When that one ends, the next follows only after an update without any: a
    // finger on its way must not meet the buttons of another question.
    hub.close(1).await;
    let seen = apple.count(8).await;
    let updates = only(&seen, "update");
    let (after, others) = updates.split_last().unwrap();
    let before = others.last().unwrap();
    assert!(before.body["question"].is_null());
    assert_eq!(before.body["open"], 1);
    assert_eq!(after.text("question"), question(2).to_string());
    assert_eq!(after.body["open"], 1);
    // Long enough to be seen; the rest is for a busy test machine.
    assert!(after.at - before.at >= Duration::from_millis(300));
    for update in [before, after] {
        assert_eq!(update.header("apns-priority"), "10");
    }
    rest(600).await;
    let seen = apple.seen();
    assert_eq!(only(&seen, "ask").len(), 2);
    assert_eq!(only(&seen, "start").len(), 0, "one alert for one question");
    let attempts = hub.record.attempts();
    let updates = attempts
        .iter()
        .filter(|attempt| attempt.purpose == PushPurpose::Activity);
    assert_eq!(updates.count(), only(&seen, "update").len());
}

#[tokio::test]
async fn a_burst_of_questions_costs_few_updates() {
    let apple = Apple::start(|_| slow(10)).await;
    let hub = Setup::of(vec![showing()]).start(&apple);
    for number in 1..=50 {
        hub.ask(number).await;
    }
    let seen = apple
        .until(|seen| {
            only(seen, "ask").len() == 50
                && only(seen, "update")
                    .last()
                    .is_some_and(|push| push.body["open"] == 50)
        })
        .await;
    assert!(only(&seen, "update").len() <= 12);
}

#[tokio::test]
async fn a_question_starts_an_activity_whose_token_then_takes_over() {
    let apple = Apple::start(|_| ok()).await;
    let mut asleep = showing();
    asleep.activity = None;
    let mut setup = Setup::of(vec![asleep]);
    // A question starts an activity only while it is news.
    setup.pace.activity_every = Duration::from_secs(20);
    let hub = setup.start(&apple);
    hub.pushes.counts(fleet(3));
    rest(200).await;
    assert!(apple.seen().is_empty(), "no question, no start");
    hub.ask(1).await;
    let seen = apple.count(2).await;
    let start = &only(&seen, "start")[0];
    assert_eq!(start.token, hex_token(0x11));
    assert_eq!(start.header("apns-priority"), "10");
    hub.ask(2).await;
    apple.count(3).await;
    rest(600).await;
    assert_eq!(apple.seen().len(), 3, "a second one is not started");
    hub.devices.send_replace(vec![showing()].into());
    let seen = apple.count(4).await;
    assert!(seen[3].is("update"));
    assert_eq!(seen[3].body["open"], 2);
}

#[tokio::test]
async fn an_old_activity_is_ended_and_started_again() {
    let apple = Apple::start(|_| ok()).await;
    let mut old = showing();
    old.activity = running(1, now_ms() - 7 * 60 * 60 * 1_000);
    let mut setup = Setup::of(vec![old]);
    // A question is news only this long, and a busy machine may need longer.
    setup.pace.activity_every = Duration::from_secs(20);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    let seen = apple.count(3).await;
    let steps: Vec<_> = seen
        .iter()
        .filter(|push| !push.is("ask"))
        .map(|push| (push.text("type").to_owned(), push.token.clone()))
        .collect();
    let step = |name: &str, number| (name.to_owned(), hex_token(number));
    assert_eq!(steps, [step("end", 0x21), step("start", 0x11)]);
    rest(600).await;
    assert_eq!(apple.seen().len(), 3);
    drop(hub);
}

#[tokio::test]
async fn a_failed_update_is_followed_by_the_newest_state_and_not_repeated() {
    let mut first = true;
    let apple = Apple::start(move |push| {
        if push.is("update") && std::mem::take(&mut first) {
            say(500, "")
        } else {
            ok()
        }
    })
    .await;
    let hub = Setup::of(vec![showing()]).start(&apple);
    hub.pushes.counts(fleet(1));
    apple.count(1).await;
    hub.pushes.counts(fleet(2));
    let seen = apple.count(2).await;
    assert_eq!(seen[1].body["working"], 2);
    assert_ne!(seen[0].header("apns-id"), seen[1].header("apns-id"));
}

#[tokio::test]
async fn too_many_updates_silence_the_activity_and_never_the_alert() {
    let apple = Apple::start(|push| {
        if push.is("update") {
            say(429, r#"{"reason":"TooManyRequests"}"#)
        } else {
            ok()
        }
    })
    .await;
    let hub = Setup::of(vec![showing()]).start(&apple);
    hub.pushes.counts(fleet(1));
    apple.count(1).await;
    for number in 1..=3 {
        hub.ask(number).await;
        rest(200).await;
    }
    let seen = apple.seen();
    assert_eq!(
        (only(&seen, "update").len(), only(&seen, "ask").len()),
        (1, 3)
    );
    let limited = hub.record.attempts();
    assert_eq!(limited[0].status, PushStatus::Limited);
}

#[tokio::test]
async fn an_ended_activity_is_news_and_stops_the_updates() {
    let apple = Apple::start(|push| {
        if push.is("update") {
            say(410, r#"{"reason":"ExpiredToken"}"#)
        } else {
            ok()
        }
    })
    .await;
    let mut hub = Setup::of(vec![showing()]).start(&apple);
    hub.pushes.counts(fleet(1));
    let news = PushNews::TokenGone {
        device: device(1).device,
        token: TokenKind::Activity,
        reason: Some("ExpiredToken".to_owned()),
    };
    assert_eq!(hub.next_news().await, news);
    hub.pushes.counts(fleet(2));
    rest(600).await;
    assert_eq!(apple.seen().len(), 1);
    // With the next question a new one may start.
    hub.ask(1).await;
    let seen = apple.count(3).await;
    assert_eq!(only(&seen, "start").len(), 1);
}
