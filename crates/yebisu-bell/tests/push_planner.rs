#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Questions and their ends on the way to several devices.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the tests of the burst and of the activity.
mod push_support;

use apns_support::*;
use push_support::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use yebisu_bell::{
    apns::DeviceToken,
    push::{PushNews, TokenKind},
};
use yebisu_bell_core::record::{PushPurpose, PushStatus};

#[tokio::test]
async fn a_question_reaches_every_device_and_its_end_replaces_it() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of((1..=3).map(device).collect()).start(&apple);
    let asked = card(1);
    hub.pushes
        .asked(asked.clone(), Duration::ZERO)
        .await
        .unwrap();
    hub.pushes
        .asked(asked.clone(), Duration::ZERO)
        .await
        .unwrap();
    let seen = apple.count(3).await;
    let mut tokens: Vec<_> = seen.iter().map(|push| push.token.clone()).collect();
    tokens.sort();
    assert_eq!(tokens, [hex_token(1), hex_token(2), hex_token(3)]);
    let expires = (asked.expires_ms / 1_000).to_string();
    for push in &seen {
        assert!(push.is("ask"));
        assert_eq!(push.header("apns-push-type"), "alert");
        assert_eq!(push.header("apns-priority"), "10");
        assert_eq!(push.header("apns-expiration"), expires);
        assert_eq!(push.header("apns-id").replace('-', ""), push.text("push"));
        assert_eq!(push.header("apns-collapse-id"), push.text("question"));
        assert_eq!(push.body["open"], 1);
        // Sealed for this device and no other.
        let owner = (1..=3)
            .map(device)
            .find(|device| device.seal.encoded() == push.text("seal"));
        assert_eq!(
            owner.unwrap().alert.unwrap(),
            DeviceToken::parse(&push.token).unwrap()
        );
    }
    hub.record.until(|attempts| attempts.len() == 3).await;

    hub.close(1).await;
    let seen = apple.count(6).await;
    for push in &seen[3..] {
        assert!(push.is("gone"));
        assert_eq!(push.text("text"), "\"answered\"");
        assert_eq!(push.header("apns-collapse-id"), push.text("question"));
        assert_eq!(push.header("apns-priority"), "10");
        assert_eq!(push.body["open"], 0);
        let ask = seen[..3]
            .iter()
            .find(|ask| ask.token == push.token)
            .unwrap();
        assert!(push.body["seq"].as_u64() > ask.body["seq"].as_u64());
        assert_ne!(push.header("apns-id"), ask.header("apns-id"));
    }
    let attempts = hub.record.until(|attempts| attempts.len() == 6).await;
    for attempt in &attempts {
        assert_eq!(attempt.question, Some(question(1)));
        assert_eq!(
            statuses(std::slice::from_ref(attempt)),
            [(1, PushStatus::Accepted)]
        );
    }
    let purposes: Vec<_> = attempts.iter().map(|attempt| attempt.purpose).collect();
    assert_eq!(purposes[..3], [PushPurpose::Ask; 3]);
    assert_eq!(purposes[3..], [PushPurpose::Gone; 3]);
    assert_eq!(apple.connections(), 1);
}

#[tokio::test]
async fn the_end_never_overtakes_its_question() {
    let apple = Apple::start(|push| if push.is("ask") { slow(300) } else { ok() }).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    hub.close(1).await;
    let seen = apple.count(2).await;
    assert!(seen[0].is("ask") && seen[1].is("gone"));
    // Not before Apple had answered the question.
    assert!(seen[1].at - seen[0].at >= Duration::from_millis(290));
}

#[tokio::test]
async fn a_question_that_ended_in_line_is_skipped_and_recorded() {
    let apple = Apple::start(|_| slow(300)).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.pace.together = 1;
    let hub = setup.start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    hub.ask(2).await;
    hub.close(2).await;
    hub.ask(3).await;
    let seen = apple.count(2).await;
    assert_eq!(seen[1].text("question"), question(3).to_string());
    hub.record.until(|attempts| attempts.len() == 3).await;
    let skipped = hub.record.about(question(2));
    assert_eq!(statuses(&skipped), [(0, PushStatus::Skipped)]);
    assert_eq!(skipped[0].purpose, PushPurpose::Ask);
    rest(400).await;
    assert_eq!(apple.seen().len(), 2);
}

/// The disk is slow and the question ends while its line is written.
#[tokio::test]
async fn the_last_moment_to_stop_is_after_the_line() {
    let apple = Apple::start(|_| ok()).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.record.cost = Duration::from_millis(600);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    rest(50).await;
    hub.close(1).await;
    let attempts = hub.record.until(|attempts| attempts.len() == 1).await;
    assert_eq!(statuses(&attempts), [(1, PushStatus::Skipped)]);
    rest(1_000).await;
    assert!(apple.seen().is_empty());
    assert_eq!(hub.record.attempts().len(), 1);
}

#[tokio::test]
async fn a_stalled_disk_does_not_hold_back_a_question() {
    let apple = Apple::start(|_| ok()).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.record.cost = Duration::from_secs(3_600);
    let hub = setup.start(&apple);
    let began = Instant::now();
    hub.ask(1).await;
    apple.count(1).await;
    assert!(began.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn a_failing_apple_gets_the_same_push_three_times() {
    let mut answers = [
        say(503, r#"{"reason":"ServiceUnavailable"}"#),
        say(429, r#"{"reason":"TooManyRequests"}"#),
        ok(),
    ]
    .into_iter();
    let apple = Apple::start(move |_| answers.next().unwrap()).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    let attempts = hub.record.until(|attempts| attempts.len() == 3).await;
    assert_eq!(
        statuses(&attempts),
        [
            (1, PushStatus::Rejected),
            (2, PushStatus::Limited),
            (3, PushStatus::Accepted)
        ]
    );
    assert_eq!(attempts[0].reason.as_deref(), Some("ServiceUnavailable"));
    assert_eq!(attempts[1].reason.as_deref(), Some("TooManyRequests"));
    let seen = apple.seen();
    for push in &seen[1..] {
        assert_eq!(push.header("apns-id"), seen[0].header("apns-id"));
        assert_eq!(push.body, seen[0].body);
    }
    rest(500).await;
    assert_eq!(apple.seen().len(), 3);
}

/// Apple refuses a stream above its limit unread, so nothing was sent.
#[tokio::test]
async fn refused_streams_leave_no_trace_in_the_record() {
    let mut refusals = 6;
    let apple = Apple::start(move |_| {
        if refusals == 0 {
            return ok();
        }
        refusals -= 1;
        Act::Refuse
    })
    .await;
    let hub = Setup::of((1..=4).map(device).collect()).start(&apple);
    hub.ask(1).await;
    let attempts = hub.record.until(|attempts| attempts.len() == 4).await;
    assert_eq!(statuses(&attempts), [(1, PushStatus::Accepted); 4]);
    assert_eq!((apple.seen().len(), apple.connections()), (10, 1));
}

/// Three attempts, then a pause, then a new push with one attempt at a time: a
/// question asked while the network was away is still told.
#[tokio::test]
async fn an_apple_that_stays_down_is_asked_again_later_while_the_question_is_open() {
    let apple = Apple::start(|_| say(500, "")).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    hub.record.until(|attempts| attempts.len() == 3).await;
    rest(100).await;
    assert_eq!(apple.seen().len(), 3, "no fourth attempt at the same push");
    hub.record.until(|attempts| attempts.len() == 4).await;
    apple.script(|_| ok());
    let attempts = hub.record.until(|attempts| attempts.len() == 5).await;
    assert_eq!(
        statuses(&attempts)[2..],
        [
            (3, PushStatus::Rejected),
            (1, PushStatus::Rejected),
            (1, PushStatus::Accepted)
        ]
    );
    assert_ne!(attempts[3].push, attempts[2].push);
    assert_ne!(attempts[4].push, attempts[3].push);
    hub.close(1).await;
    assert!(apple.count(6).await[5].is("gone"));
}

/// "Too many" is said about one device, so its pause does not end because Apple
/// takes the pushes to another one.
#[tokio::test]
async fn a_limited_device_is_left_alone_while_others_are_told() {
    let apple = Apple::start(|push| {
        if push.token == hex_token(1) {
            say(429, r#"{"reason":"TooManyRequests"}"#)
        } else {
            ok()
        }
    })
    .await;
    let mut setup = Setup::of(vec![device(1), device(2)]);
    setup.pace.again = vec![Duration::from_secs(60)];
    let hub = setup.start(&apple);
    hub.ask(1).await;
    hub.record.until(|attempts| attempts.len() == 4).await;
    hub.ask(2).await;
    hub.record.until(|attempts| attempts.len() == 8).await;
    rest(500).await;
    assert_eq!(hub.record.attempts().len(), 8);
}

#[tokio::test]
async fn a_question_that_ends_between_attempts_is_not_tried_again() {
    let apple = Apple::start(|_| say(500, "")).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.pace.pause = Duration::from_millis(100);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    hub.record.until(|attempts| attempts.len() == 1).await;
    hub.close(1).await;
    rest(1_000).await;
    // No second attempt, and no end of a question the device never saw.
    assert_eq!(apple.seen().len(), 1);
    assert_eq!(hub.record.attempts().len(), 1);
}

/// Apple took the push and the answer was lost: the device may show it.
#[tokio::test]
async fn an_unknown_fate_counts_as_shown() {
    let apple = Apple::start(|push| if push.is("ask") { Act::Silence } else { ok() }).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.timing.attempt = Duration::from_millis(300);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    let attempts = hub.record.until(|attempts| attempts.len() == 3).await;
    assert_eq!(
        statuses(&attempts),
        [1, 2, 3].map(|attempt| (attempt, PushStatus::Unreachable))
    );
    hub.close(1).await;
    let seen = apple
        .until(|seen| seen.iter().any(|push| push.is("gone")))
        .await;
    // Every attempt took a fresh connection, because the last one kept silent.
    assert!(apple.connections() >= 3);
    assert_eq!(
        seen.last().unwrap().text("question"),
        question(1).to_string()
    );
}

/// The real limits: even an Apple that never answers cannot hold a push longer
/// than ten seconds. The eleventh is for a busy test machine.
#[tokio::test]
async fn three_silent_attempts_end_within_ten_seconds() {
    let apple = Apple::start(|_| Act::Silence).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.pace = yebisu_bell::push::Pace::default();
    setup.timing = yebisu_bell::apns::Timing::default();
    let hub = setup.start(&apple);
    let began = Instant::now();
    hub.ask(1).await;
    let attempts = hub.record.until(|attempts| attempts.len() == 3).await;
    assert!(began.elapsed() < Duration::from_secs(11));
    assert!(
        attempts
            .iter()
            .all(|attempt| attempt.status == PushStatus::Unreachable)
    );
    rest(1_000).await;
    assert_eq!(apple.seen().len(), 3);
}

#[tokio::test]
async fn a_device_revoked_during_the_line_is_not_asked() {
    let apple = Apple::start(|_| ok()).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.record.cost = Duration::from_millis(600);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    rest(50).await;
    hub.devices.send_replace(Vec::new().into());
    rest(1_500).await;
    assert!(apple.seen().is_empty());
}

#[tokio::test]
async fn a_refused_key_is_news_and_not_repeated() {
    let apple = Apple::start(|_| say(403, r#"{"reason":"InvalidProviderToken"}"#)).await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    let news = PushNews::Refused {
        device: device(1).device,
        token: TokenKind::Alert,
        reason: Some("InvalidProviderToken".to_owned()),
    };
    assert_eq!(hub.next_news().await, news);
    rest(500).await;
    assert_eq!(apple.seen().len(), 1);
}

/// `status` shows a refusal until this is heard. It says nothing about the other
/// device, whose pushes can need another key.
#[tokio::test]
async fn a_push_that_is_taken_after_a_refusal_is_news_once() {
    let refuse = Arc::new(AtomicBool::new(true));
    let refuses = refuse.clone();
    let apple = Apple::start(move |push| {
        if push.token == hex_token(1) && refuses.load(Ordering::SeqCst) {
            say(403, r#"{"reason":"InvalidProviderToken"}"#)
        } else {
            ok()
        }
    })
    .await;
    let mut hub = Setup::of(vec![device(1), device(2)]).start(&apple);
    let (device, token) = (device(1).device, TokenKind::Alert);
    hub.ask(1).await;
    let refused = hub.next_news().await;
    assert!(matches!(refused, PushNews::Refused { device: one, .. } if one == device));
    apple.count(2).await;
    refuse.store(false, Ordering::SeqCst);
    hub.ask(2).await;
    assert_eq!(
        hub.next_news().await,
        PushNews::TakenAgain { device, token }
    );
    hub.ask(3).await;
    apple.count(6).await;
    rest(200).await;
    assert!(hub.news.try_recv().is_err());
}

/// The app was opened while the push was on its way, so its token is a new one.
#[tokio::test]
async fn a_refusal_is_not_forgotten_with_a_token() {
    let count = AtomicUsize::new(0);
    let apple = Apple::start(move |_| match count.fetch_add(1, Ordering::SeqCst) {
        0 => Act::Say {
            status: 403,
            body: r#"{"reason":"InvalidProviderToken"}"#,
            after: Duration::from_millis(200),
        },
        _ => ok(),
    })
    .await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    let mut newer = device(1);
    newer.registered_ms += 1;
    hub.devices.send_replace(vec![newer].into());
    assert!(matches!(hub.next_news().await, PushNews::Refused { .. }));
    hub.ask(2).await;
    assert!(matches!(hub.next_news().await, PushNews::TakenAgain { .. }));
}

#[tokio::test]
async fn a_payload_that_cannot_be_made_is_recorded() {
    let apple = Apple::start(|_| ok()).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.bodies.broken = vec![question(1)];
    let hub = setup.start(&apple);
    hub.ask(1).await;
    hub.ask(2).await;
    hub.record.until(|attempts| attempts.len() == 2).await;
    let unsent = hub.record.about(question(1));
    assert_eq!(statuses(&unsent), [(0, PushStatus::Rejected)]);
    assert_eq!(unsent[0].reason.as_deref(), Some("payload"));
    hub.close(1).await;
    rest(200).await;
    assert_eq!(apple.seen().len(), 1, "nothing to replace on the device");
}

#[tokio::test]
async fn a_revoked_device_gets_nothing_more() {
    let apple = Apple::start(|push| {
        if push.token == hex_token(1) {
            say(500, "")
        } else {
            ok()
        }
    })
    .await;
    let mut setup = Setup::of(vec![device(1), device(2)]);
    setup.pace.pause = Duration::from_millis(100);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    apple.count(2).await;
    hub.devices.send_replace(vec![device(2)].into());
    rest(100).await;
    hub.ask(2).await;
    hub.close(1).await;
    rest(1_000).await;
    let seen = apple.seen();
    let to = |number| {
        seen.iter()
            .filter(|push| push.token == hex_token(number))
            .count()
    };
    assert_eq!((to(1), to(2)), (1, 3));
}

#[tokio::test]
async fn a_device_that_never_registered_is_written_down_as_not_told() {
    let apple = Apple::start(|_| ok()).await;
    let mut silent = device(1);
    silent.alert = None;
    let hub = Setup::of(vec![silent, device(2)]).start(&apple);
    hub.ask(1).await;
    hub.record.until(|attempts| attempts.len() >= 2).await;
    rest(200).await;
    let own = device(1).device;
    let attempts = hub.record.attempts();
    let own: Vec<_> = attempts.iter().filter(|one| one.device == own).collect();
    assert_eq!(own.len(), 1);
    assert_eq!((own[0].attempt, own[0].status), (0, PushStatus::Gone));
    assert_eq!(own[0].reason.as_deref(), Some("no_token"));
    assert_eq!(apple.seen().len(), 1);
}

#[tokio::test]
async fn the_planner_sends_what_is_in_line_before_it_ends() {
    let apple = Apple::start(|_| slow(50)).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.pace.together = 1;
    let hub = setup.start(&apple);
    for number in 1..=5 {
        hub.ask(number).await;
    }
    drop(hub.pushes);
    tokio::time::timeout(Duration::from_secs(5), hub.task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(apple.seen().len(), 5);
    assert_eq!(hub.record.attempts().len(), 5);
}

#[tokio::test]
async fn nothing_secret_leaves_the_payload() {
    let apple = Apple::start(|push| {
        if push.token == hex_token(1) {
            say(400, r#"{"reason":"BadDeviceToken"}"#)
        } else {
            ok()
        }
    })
    .await;
    let mut both = device(2);
    both.activity_start = Some(token(0x12));
    both.activity = running(2, 0);
    let devices = vec![device(1), both];
    let mut hub = Setup::of(devices.clone()).start(&apple);
    hub.ask(1).await;
    let news = hub.next_news().await;
    hub.record.until(|attempts| attempts.len() >= 3).await;
    let lines: Vec<_> = hub
        .record
        .lines()
        .iter()
        .map(|line| serde_json::to_string(line).unwrap())
        .collect();
    let printed = format!(
        "{news:?} {devices:?} {:?} {:?} {}",
        hub.pushes,
        hub.record.lines(),
        lines.join("\n")
    );
    let jwt = apple.seen()[0].header("authorization").to_owned();
    let seal = device(2).seal.encoded();
    let tokens = [1, 2, 0x12, 0x22].map(hex_token);
    for hidden in tokens.iter().chain([&jwt, &seal, &SECRET_TITLE.to_owned()]) {
        assert!(!printed.contains(hidden.as_str()), "{hidden}");
    }
}

/// Somebody is at the terminal. Only what they leave open reaches a device.
#[tokio::test]
async fn a_held_question_waits_and_is_not_told_when_it_ends_first() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    let held = Duration::from_millis(400);
    let ask = |number| hub.pushes.asked(card(number), held);
    let began = Instant::now();
    ask(1).await.unwrap();
    ask(2).await.unwrap();
    hub.close(1).await;
    // Another one gets through meanwhile, which is no reason to hurry.
    hub.ask(3).await;
    let seen = apple.count(2).await;
    assert!(began.elapsed() >= held);
    let told: Vec<_> = seen.iter().map(|push| push.text("question")).collect();
    assert_eq!(told, [question(3).to_string(), question(2).to_string()]);
    let attempts = hub.record.until(|attempts| attempts.len() == 3).await;
    let never = attempts
        .iter()
        .find(|one| one.question == Some(question(1)));
    let never = never.unwrap();
    assert_eq!((never.attempt, never.status), (0, PushStatus::Skipped));
    assert_eq!(never.reason.as_deref(), Some("closed"));
    // A closed question that was told is taken back as always.
    hub.close(2).await;
    assert!(apple.count(3).await[2].is("gone"));
}
