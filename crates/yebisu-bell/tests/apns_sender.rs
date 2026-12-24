#![allow(clippy::unwrap_used, clippy::expect_used)]
//! One attempt at a time, against a stand-in for Apple.

#[allow(dead_code)] // The planner's tests use the rest.
mod apns_support;

use apns_support::*;
use p256::ecdsa::VerifyingKey;
use std::{
    future::pending,
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_bell::apns::{
    Cause, Endpoint, Host, MAX_PAYLOAD, Priority, Push, PushType, Reply, Sender, Timing, Verdict,
};
use yebisu_bell_core::{id::PushId, record::PushStatus};

const NOW_S: u64 = 1_798_104_297;
const LONG: Duration = Duration::from_secs(5);

fn push(push_type: PushType) -> Push {
    Push {
        id: PushId::from_bytes([0xab; 16]),
        body: br#"{"aps":{},"sealed":"c2VjcmV0"}"#.to_vec(),
        push_type,
        priority: Priority::Now,
        collapse_id: Some("collapse".to_owned()),
        expires_s: NOW_S + 60,
    }
}

async fn send(sender: &Sender) -> Reply {
    send_within(sender, LONG).await
}

async fn send_within(sender: &Sender, limit: Duration) -> Reply {
    let push = push(PushType::Alert);
    sender
        .attempt(Host::Production, &token(1), &push, NOW_S, limit, pending())
        .await
}

#[tokio::test]
async fn a_push_carries_everything_apple_and_the_device_need() {
    let apple = Apple::start(|_| ok()).await;
    let key = throwaway_key();
    let endpoint = Endpoint::trial(&format!("http://{}/", apple.address)).unwrap();
    let sender = Sender::new(config(key.clone()), endpoint, quick()).unwrap();

    let alert = push(PushType::Alert);
    let activity = Push {
        priority: Priority::WhenConvenient,
        collapse_id: None,
        ..push(PushType::LiveActivity)
    };
    for (environment, push) in [(Host::Production, &alert), (Host::Sandbox, &activity)] {
        let reply = sender
            .attempt(environment, &token(1), push, NOW_S, LONG, pending())
            .await;
        assert_eq!(reply.verdict, Verdict::Accepted);
        assert_eq!(reply.status(), PushStatus::Accepted);
    }

    let seen = apple.seen();
    let first = &seen[0];
    assert_eq!(first.host, PRODUCTION);
    assert_eq!(first.token, hex_token(1));
    assert_eq!(first.text("sealed"), "c2VjcmV0");
    for (name, value) in [
        ("apns-id", "abababab-abab-abab-abab-abababababab"),
        ("apns-push-type", "alert"),
        ("apns-topic", "com.example.bell"),
        ("apns-priority", "10"),
        ("apns-expiration", "1798104357"),
        ("apns-collapse-id", "collapse"),
        ("content-type", "application/json"),
    ] {
        assert_eq!(first.header(name), value, "{name}");
    }
    let (header, claims) = open_jwt(first.header("authorization"), &VerifyingKey::from(&key));
    assert_eq!(header["alg"], "ES256");
    assert_eq!(header["kid"], KEY);
    assert_eq!(claims["iss"], TEAM);
    assert_eq!(claims["iat"], NOW_S);

    let second = &seen[1];
    assert_eq!(second.host, SANDBOX);
    assert_eq!(second.header("apns-push-type"), "liveactivity");
    assert_eq!(
        second.header("apns-topic"),
        "com.example.bell.push-type.liveactivity"
    );
    assert_eq!(second.header("apns-priority"), "5");
    assert!(!second.headers.contains_key("apns-collapse-id"));
    // One provider token for both: Apple refuses one that changes too often.
    assert_eq!(
        second.header("authorization"),
        first.header("authorization")
    );
}

#[tokio::test]
async fn every_answer_keeps_its_reason() {
    let table = [
        (
            410,
            r#"{"reason":"Unregistered","timestamp":1}"#,
            Verdict::Gone,
            PushStatus::Gone,
            "Unregistered",
        ),
        (
            410,
            r#"{"reason":"ExpiredToken"}"#,
            Verdict::Gone,
            PushStatus::Gone,
            "ExpiredToken",
        ),
        (
            400,
            r#"{"reason":"BadDeviceToken"}"#,
            Verdict::BadToken,
            PushStatus::Rejected,
            "BadDeviceToken",
        ),
        // A wrong topic is a wrong setting, not a dead token.
        (
            400,
            r#"{"reason":"DeviceTokenNotForTopic"}"#,
            Verdict::Refused,
            PushStatus::Rejected,
            "DeviceTokenNotForTopic",
        ),
        (
            403,
            r#"{"reason":"BadEnvironmentKeyIdInToken"}"#,
            Verdict::Refused,
            PushStatus::Rejected,
            "BadEnvironmentKeyIdInToken",
        ),
        (
            429,
            r#"{"reason":"TooManyRequests"}"#,
            Verdict::Limited,
            PushStatus::Limited,
            "TooManyRequests",
        ),
        (
            500,
            r#"{"reason":"InternalServerError"}"#,
            Verdict::Down,
            PushStatus::Rejected,
            "InternalServerError",
        ),
        (
            503,
            r#"{"reason":"Shutdown"}"#,
            Verdict::Down,
            PushStatus::Rejected,
            "Shutdown",
        ),
        (
            503,
            "not json",
            Verdict::Down,
            PushStatus::Rejected,
            "http503",
        ),
        (
            400,
            r#"{"reason":"<b>\u202e no word"}"#,
            Verdict::Refused,
            PushStatus::Rejected,
            "http400",
        ),
        (
            400,
            r#"{"reason":""}"#,
            Verdict::Refused,
            PushStatus::Rejected,
            "http400",
        ),
    ];
    let mut answers = table.into_iter();
    let apple = Apple::start(move |_| {
        let (status, body, ..) = answers.next().unwrap();
        say(status, body)
    })
    .await;
    let sender = sender_to(apple.address, quick());
    for (status, body, verdict, recorded, reason) in table {
        let reply = send(&sender).await;
        assert_eq!(reply.verdict, verdict, "{status} {body}");
        assert_eq!(reply.status(), recorded, "{status} {body}");
        assert_eq!(reply.reason.as_deref(), Some(reason), "{status} {body}");
    }
    assert_eq!(apple.connections(), 1);
}

#[tokio::test]
async fn a_reason_of_any_size_is_bounded() {
    let long: &'static str = Box::leak(format!(r#"{{"reason":"{}"}}"#, "A".repeat(100_000)).into());
    let apple = Apple::start(move |_| say(400, long)).await;
    let reply = send(&sender_to(apple.address, quick())).await;
    assert_eq!(reply.reason.as_deref(), Some("http400"));
}

#[tokio::test]
async fn a_silent_apple_costs_one_attempt_and_the_connection() {
    let mut first = true;
    let apple = Apple::start(move |_| {
        if std::mem::take(&mut first) {
            Act::Silence
        } else {
            ok()
        }
    })
    .await;
    let timing = Timing {
        attempt: Duration::from_secs(1),
        ..quick()
    };
    let sender = sender_to(apple.address, timing);
    let began = Instant::now();
    let reply = send(&sender).await;
    assert_eq!(reply.verdict, Verdict::Unreachable(Cause::Silent));
    assert_eq!(reply.reason.as_deref(), Some("timeout"));
    assert!(reply.may_have_arrived());
    assert!(began.elapsed() < Duration::from_secs(3));
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!(apple.connections(), 2);
}

#[tokio::test]
async fn a_shorter_limit_wins_over_the_attempt_limit() {
    let apple = Apple::start(|_| Act::Silence).await;
    let sender = sender_to(apple.address, quick());
    let began = Instant::now();
    let reply = send_within(&sender, Duration::from_millis(500)).await;
    assert!(matches!(reply.verdict, Verdict::Unreachable(_)));
    assert!(began.elapsed() < Duration::from_millis(2_500));
}

/// The network changed under a kept connection: it looks open and is dead.
#[tokio::test]
async fn a_dead_kept_connection_costs_one_attempt() {
    let apple = Apple::start(|_| ok()).await;
    let wire = Wire::to(apple.address).await;
    let sender = sender_to(wire.address, quick());
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    wire.cut();
    let reply = send_within(&sender, Duration::from_millis(300)).await;
    assert_eq!(reply.verdict, Verdict::Unreachable(Cause::Silent));
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!(apple.connections(), 2);
}

#[tokio::test]
async fn an_idle_dead_connection_is_found_before_the_next_push() {
    let apple = Apple::start(|_| ok()).await;
    let wire = Wire::to(apple.address).await;
    let sender = sender_to(
        wire.address,
        Timing {
            ping_every: Duration::from_millis(100),
            ping_wait: Duration::from_secs(1),
            ..quick()
        },
    );
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    // Probes keep a healthy idle connection.
    rest(500).await;
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!(apple.connections(), 1);
    wire.cut();
    rest(1_800).await;
    // At the first attempt, which the dead connection would have used up.
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!(apple.connections(), 2);
}

#[tokio::test]
async fn a_connection_apple_closes_is_replaced() {
    let mut first = true;
    let apple = Apple::start(move |_| {
        if std::mem::take(&mut first) {
            Act::HangUp
        } else {
            ok()
        }
    })
    .await;
    let sender = sender_to(apple.address, quick());
    let reply = send(&sender).await;
    assert_eq!(reply.verdict, Verdict::Unreachable(Cause::Broken));
    assert!(reply.may_have_arrived());
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    // Closed while idle: the next push does not even notice.
    apple.close_all();
    rest(100).await;
    assert_eq!(send(&sender).await.verdict, Verdict::Accepted);
    assert_eq!(apple.connections(), 3);
}

#[tokio::test]
async fn nobody_listening_means_certainly_not_sent() {
    let address = {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap()
    };
    let reply = send(&sender_to(address, quick())).await;
    assert_eq!(reply.verdict, Verdict::Unreachable(Cause::Connect));
    assert_eq!(reply.reason.as_deref(), Some("tcp"));
    assert!(!reply.may_have_arrived());
    assert_eq!(reply.status(), PushStatus::Unreachable);
}

#[tokio::test]
async fn a_burst_shares_one_connection() {
    let apple = Apple::start(|_| slow(200)).await;
    let patient = Timing {
        attempt: Duration::from_secs(20),
        ..quick()
    };
    let sender = Arc::new(sender_to(apple.address, patient));
    let mut sending = tokio::task::JoinSet::new();
    for _ in 0..64 {
        let sender = sender.clone();
        let limit = Duration::from_secs(20);
        sending.spawn(async move { send_within(&sender, limit).await.verdict });
    }
    let began = Instant::now();
    for verdict in sending.join_all().await {
        assert_eq!(verdict, Verdict::Accepted);
    }
    // Side by side: one after the other would take more than twelve seconds.
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!(apple.connections(), 1);
}

#[tokio::test]
async fn an_old_provider_token_is_replaced_once_and_a_wrong_clock_is_named() {
    let apple = Apple::start(|_| say(403, r#"{"reason":"ExpiredProviderToken"}"#)).await;
    let sender = sender_to(apple.address, quick());
    let at = async |now_s| {
        let push = push(PushType::Alert);
        sender
            .attempt(Host::Production, &token(1), &push, now_s, LONG, pending())
            .await
    };
    let first = at(NOW_S).await;
    assert_eq!(first.verdict, Verdict::StaleKey);
    assert!(first.may_repeat());
    let second = at(NOW_S + 1).await;
    assert_eq!(second.verdict, Verdict::WrongClock);
    assert_eq!(second.reason.as_deref(), Some("ExpiredProviderToken"));
    assert!(!second.may_repeat() && second.may_work_later());
    assert_eq!(at(NOW_S + 2).await.verdict, Verdict::WrongClock);
    let seen = apple.seen();
    let used = |index: usize| seen[index].header("authorization").to_owned();
    assert_ne!(used(0), used(1));
    // Not signed anew for every push: Apple limits that too.
    assert_eq!(used(1), used(2));
    // Later it may.
    assert_eq!(at(NOW_S + 1_300).await.verdict, Verdict::StaleKey);
}

#[tokio::test]
async fn what_apple_would_refuse_for_its_size_is_not_sent() {
    let apple = Apple::start(|_| ok()).await;
    let sender = sender_to(apple.address, quick());
    let fits = Push {
        body: format!(r#"{{"a":"{}"}}"#, "x".repeat(MAX_PAYLOAD - 8)).into_bytes(),
        ..push(PushType::Alert)
    };
    assert_eq!(fits.body.len(), MAX_PAYLOAD);
    let mut too_long = fits.clone();
    too_long.body.push(b' ');
    let long_id = Push {
        collapse_id: Some("c".repeat(65)),
        ..push(PushType::Alert)
    };
    for (push, verdict) in [
        (fits, Verdict::Accepted),
        (too_long, Verdict::Refused),
        (long_id, Verdict::Refused),
    ] {
        let reply = sender
            .attempt(Host::Production, &token(1), &push, NOW_S, LONG, pending())
            .await;
        assert_eq!(reply.verdict, verdict);
    }
    assert_eq!(apple.seen().len(), 1);
}

#[tokio::test]
async fn the_key_can_be_checked_without_a_device() {
    let apple = Apple::start(|_| say(400, r#"{"reason":"BadDeviceToken"}"#)).await;
    let sender = sender_to(apple.address, quick());
    let reply = sender.check(NOW_S).await.unwrap();
    assert_eq!(reply.verdict, Verdict::BadToken);
    assert_eq!(apple.seen()[0].token, "0".repeat(64));
    assert_eq!(apple.seen()[0].host, PRODUCTION);
}

#[test]
fn a_trial_endpoint_is_this_machine_only() {
    assert!(Endpoint::trial("http://127.0.0.1:9000").unwrap().is_trial());
    assert!(!Endpoint::apple().is_trial());
    for url in [
        "https://127.0.0.1:9000",
        "http://127.0.0.1",
        "http://127.0.0.1:0",
        "http://127.0.0.2:9000",
        "http://localhost:9000",
        "http://[::1]:9000",
        "http://0.0.0.0:9000",
        "http://192.168.0.2:9000",
        "http://127.0.0.1:9000@example.com",
        "http://127.0.0.1:9000/3/device",
        "http://api.push.apple.com:443",
        "",
    ] {
        let error = Endpoint::trial(url).unwrap_err();
        assert_eq!(
            error.to_string(),
            "a trial endpoint must be http://127.0.0.1:PORT",
            "{url}"
        );
    }
}

#[tokio::test]
async fn nothing_secret_is_printed() {
    let apple = Apple::start(|_| ok()).await;
    let key = throwaway_key();
    let secret = key
        .to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let endpoint = Endpoint::trial(&format!("http://{}", apple.address)).unwrap();
    let sender = Sender::new(config(key), endpoint, quick()).unwrap();
    let push = push(PushType::Alert);
    let token = token(7);
    let reply = sender
        .attempt(Host::Production, &token, &push, NOW_S, LONG, pending())
        .await;
    let jwt = apple.seen()[0].header("authorization").to_owned();
    let jwt = jwt.strip_prefix("bearer ").unwrap();
    let printed = format!("{sender:?} {push:?} {token:?} {reply:?} {sender:#?} {push:#?}");
    for hidden in [jwt, &secret, &hex_token(7), "c2VjcmV0", "collapse"] {
        assert!(!printed.to_lowercase().contains(&hidden.to_lowercase()));
    }
}
