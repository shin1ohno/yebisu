#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Tokens that are dead, wrong, or replaced while a push is on its way.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use push_support::*;
use std::time::{Duration, Instant};
use yebisu_bell::{
    apns::Host,
    push::{PushDevice, PushNews, TokenKind},
};
use yebisu_bell_core::record::PushStatus;

const BAD_TOKEN: &str = r#"{"reason":"BadDeviceToken"}"#;
const UNREGISTERED: &str = r#"{"reason":"Unregistered","timestamp":1}"#;
const LONG: Duration = Duration::from_secs(60);

fn hosts(seen: &[Seen]) -> Vec<&str> {
    seen.iter().map(|push| push.host.as_str()).collect()
}

/// The answer about `old` comes only after the device had time to name another.
fn dead_and_slow(old: u8) -> impl FnMut(&Seen) -> Act {
    move |push| {
        if push.token == hex_token(old) {
            Act::Say {
                status: 410,
                body: UNREGISTERED,
                after: Duration::from_millis(400),
            }
        } else {
            ok()
        }
    }
}

#[tokio::test]
async fn a_dead_token_is_reported_and_left_alone_until_the_device_registers_again() {
    let dead = r#"{"reason":"Unregistered","timestamp":1}"#;
    let apple = Apple::start(move |_| say(410, dead)).await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    let news = PushNews::TokenGone {
        device: device(1).device,
        token: TokenKind::Alert,
        reason: Some("Unregistered".to_owned()),
    };
    assert_eq!(hub.next_news().await, news);
    // The next question is not sent, and the record says why.
    hub.ask(2).await;
    hub.record.until(|attempts| attempts.len() == 2).await;
    let unsent = hub.record.about(question(2));
    assert_eq!(statuses(&unsent), [(0, PushStatus::Gone)]);
    assert_eq!(apple.seen().len(), 1);
    // The device comes back with the same token: both open questions follow.
    apple.script(|_| ok());
    let mut again = device(1);
    again.registered_ms = 2;
    hub.devices.send_replace(vec![again].into());
    let seen = apple.count(3).await;
    assert_eq!(seen[1].text("question"), question(1).to_string());
    assert_eq!(seen[2].text("question"), question(2).to_string());
}

#[tokio::test]
async fn a_bad_token_is_dead_only_when_both_environments_say_so() {
    let apple = Apple::start(|_| say(400, BAD_TOKEN)).await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    let news = PushNews::TokenGone {
        device: device(1).device,
        token: TokenKind::Alert,
        reason: Some("BadDeviceToken".to_owned()),
    };
    assert_eq!(hub.next_news().await, news);
    let hosts: Vec<_> = apple.seen().iter().map(|push| push.host.clone()).collect();
    assert_eq!(hosts, [PRODUCTION, SANDBOX]);
    assert_eq!(
        statuses(&hub.record.attempts()),
        [(1, PushStatus::Rejected), (2, PushStatus::Gone)]
    );
}

#[tokio::test]
async fn a_wrong_environment_is_named_and_the_question_still_arrives() {
    let apple = Apple::start(|push| match push.host.as_str() {
        PRODUCTION => say(400, BAD_TOKEN),
        _ => ok(),
    })
    .await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    let news = PushNews::WrongEnvironment {
        device: device(1).device,
        token: TokenKind::Alert,
        works_in: Host::Sandbox,
    };
    assert_eq!(hub.next_news().await, news);
    // Its end takes the same way, and later questions are not held back.
    hub.close(1).await;
    hub.ask(2).await;
    let delivered = |seen: &[Seen], kind: &str| {
        seen.iter()
            .filter(|push| push.host == SANDBOX && push.is(kind))
            .count()
    };
    apple
        .until(|seen| delivered(seen, "gone") == 1 && delivered(seen, "ask") == 2)
        .await;
}

/// A key for one environment cannot tell whether the token lives in the other.
/// That is no trouble with the key, and asking once is enough.
#[tokio::test]
async fn a_bad_token_that_cannot_be_checked_is_not_called_dead() {
    let apple = Apple::start(|push| match push.host.as_str() {
        PRODUCTION => say(400, BAD_TOKEN),
        _ => say(403, r#"{"reason":"BadEnvironmentKeyIdInToken"}"#),
    })
    .await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    let news = PushNews::TokenUnclear {
        device: device(1).device,
        token: TokenKind::Alert,
    };
    hub.ask(1).await;
    assert_eq!(hub.next_news().await, news);
    hub.ask(2).await;
    assert_eq!(hub.next_news().await, news);
    assert_eq!(hosts(&apple.seen()), [PRODUCTION, SANDBOX, PRODUCTION]);
    let attempts = hub.record.until(|attempts| attempts.len() == 3).await;
    assert!(
        attempts
            .iter()
            .all(|attempt| attempt.status == PushStatus::Rejected)
    );
}

/// The last attempt leaves no room to ask the other environment, so the next
/// round does, and the question arrives.
#[tokio::test]
async fn a_bad_token_at_the_last_attempt_is_checked_in_the_next_round() {
    let mut hiccups = 2;
    let apple = Apple::start(move |push| {
        if hiccups > 0 {
            hiccups -= 1;
            say(500, "")
        } else if push.host == PRODUCTION {
            say(400, BAD_TOKEN)
        } else {
            ok()
        }
    })
    .await;
    let mut hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    let news = PushNews::WrongEnvironment {
        device: device(1).device,
        token: TokenKind::Alert,
        works_in: Host::Sandbox,
    };
    assert_eq!(hub.next_news().await, news);
    let attempts = hub.record.until(|attempts| attempts.len() == 5).await;
    assert_eq!(
        statuses(&attempts)[2..],
        [
            (3, PushStatus::Rejected),
            (1, PushStatus::Rejected),
            (2, PushStatus::Accepted)
        ]
    );
}

/// Not after a pause, and without news that the list's owner would take for news
/// about the new token.
#[tokio::test]
async fn a_token_replaced_during_the_push_gets_the_question_at_once() {
    let apple = Apple::start(dead_and_slow(1)).await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.pace.again = vec![LONG];
    let mut hub = setup.start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    let renewed = PushDevice {
        alert: Some(token(0x51)),
        registered_ms: 2,
        ..device(1)
    };
    hub.devices.send_replace(vec![renewed].into());
    let began = Instant::now();
    let seen = apple.count(2).await;
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(seen[1].token, hex_token(0x51));
    assert!(seen[1].is("ask"));
    hub.close(1).await;
    let seen = apple.count(3).await;
    assert_eq!(seen[2].token, hex_token(0x51));
    assert!(seen[2].is("gone"));
    assert!(hub.news.try_recv().is_err());
}

/// Whenever the app opens, the device registers, mostly with the same token. A
/// question that Apple took meanwhile must not alert a second time.
#[tokio::test]
async fn a_registration_during_the_push_does_not_repeat_the_question() {
    let apple = Apple::start(|_| slow(400)).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    let again = PushDevice {
        registered_ms: 2,
        ..device(1)
    };
    hub.devices.send_replace(vec![again].into());
    rest(1_200).await;
    assert_eq!(apple.seen().len(), 1);
}

/// The token that starts an activity can be replaced as well.
#[tokio::test]
async fn an_activity_starts_with_the_token_that_replaced_a_dead_one() {
    let apple = Apple::start(dead_and_slow(0x11)).await;
    let ready = |start, registered_ms| PushDevice {
        activity_start: Some(token(start)),
        registered_ms,
        ..device(1)
    };
    let mut setup = Setup::of(vec![ready(0x11, 1)]);
    setup.pace.activity_every = LONG;
    let hub = setup.start(&apple);
    hub.ask(1).await;
    let starts = |seen: &[Seen]| seen.iter().filter(|push| push.is("start")).count();
    apple.until(|seen| starts(seen) == 1).await;
    hub.devices.send_replace(vec![ready(0x51, 2)].into());
    let seen = apple.until(|seen| starts(seen) == 2).await;
    let last = seen.iter().rfind(|push| push.is("start")).unwrap();
    assert_eq!(last.token, hex_token(0x51));
}

/// No answer to the first attempt counts as "may be there", but not when the
/// second attempt shows that the token was bad all along.
#[tokio::test]
async fn a_question_sent_to_a_bad_token_is_told_after_the_next_registration() {
    let apple = Apple::start(|push| match push.host.as_str() {
        PRODUCTION => say(400, BAD_TOKEN),
        _ => say(403, r#"{"reason":"BadEnvironmentKeyIdInToken"}"#),
    })
    .await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.timing.attempt = Duration::from_millis(500);
    let mut hub = setup.start(&apple);
    hub.ask(1).await;
    hub.next_news().await;
    let mut first = true;
    apple.script(move |_| {
        if std::mem::take(&mut first) {
            Act::Silence
        } else {
            say(400, BAD_TOKEN)
        }
    });
    hub.ask(2).await;
    hub.next_news().await;
    assert_eq!(apple.seen().len(), 4);
    apple.script(|_| ok());
    let again = PushDevice {
        registered_ms: 2,
        ..device(1)
    };
    hub.devices.send_replace(vec![again].into());
    let seen = apple.count(6).await;
    let told = seen[4..].iter().map(|push| push.text("question"));
    let asked = [1, 2].map(|number| question(number).to_string());
    assert_eq!(told.collect::<Vec<_>>(), asked);
}
