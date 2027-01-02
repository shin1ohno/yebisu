#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Two hundred questions at once to four devices, with an Apple that is slow,
//! answers out of order, fails now and then and loses pushes.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::{gate::Gate, *};
use push_support::*;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use yebisu_bell::push::PushDevice;
use yebisu_bell_core::record::{PushPurpose, PushStatus};

const QUESTIONS: u16 = 200;
const DEVICES: u8 = 4;

/// A number that looks random and is the same for the same push and `salt`.
fn mix(push: &Seen, salt: u64) -> u64 {
    let id = push.header("apns-id").as_bytes();
    id.iter().fold(salt, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    }) >> 16
}

fn devices() -> Vec<PushDevice> {
    (1..=DEVICES).map(device).collect()
}

fn of_question(push: &Seen) -> (String, String) {
    (push.token.clone(), push.text("question").to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_arrives_in_seconds() {
    // As far away as Apple may be, answers come back out of order, and the first
    // push has to prove the key alone.
    let apple = Apple::start(|push| slow(100 + mix(push, 1) % 200)).await;
    let gate = Gate::before(apple.address).await;
    let mut setup = Setup::of(devices());
    setup.record.cost = Duration::from_millis(2);
    let hub = setup.start_at(gate.address);
    let began = Instant::now();
    for number in 1..=QUESTIONS {
        hub.ask(number).await;
    }
    let all = usize::from(QUESTIONS) * usize::from(DEVICES);
    let seen = apple.count(all).await;
    let mut times: Vec<_> = seen.iter().map(|push| push.at - began).collect();
    times.sort();
    println!(
        "{all} pushes: median {:?}, 95% {:?}, last {:?}",
        times[all / 2],
        times[all * 95 / 100],
        times[all - 1]
    );
    // About five seconds. One after the other would take forty; the rest is for
    // a machine that runs other tests as well.
    assert!(times[all - 1] < Duration::from_secs(20));
    // Each once, none forgotten, and no device flooded.
    let distinct: HashSet<_> = seen.iter().map(of_question).collect();
    assert_eq!(distinct.len(), all);
    assert!(apple.most_under_way() <= 8, "{}", apple.most_under_way());
    assert_eq!((apple.connections(), gate.too_many()), (1, 0));
    hub.record.until(|attempts| attempts.len() == all).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rough_burst_ends_in_the_right_state_on_every_device() {
    let mut requests = 0;
    let apple = Apple::start(move |push| {
        let after = Duration::from_millis(5 + mix(push, 1) % 60);
        // All attempts of a push have one identifier, so a counter decides which
        // of them fail.
        requests += 1;
        let (status, body) = match mix(push, requests) % 20 {
            0 => (500, r#"{"reason":"InternalServerError"}"#),
            1 => (503, r#"{"reason":"ServiceUnavailable"}"#),
            2 => (429, r#"{"reason":"TooManyRequests"}"#),
            _ => (200, ""),
        };
        Act::Say {
            status,
            body,
            after,
        }
    })
    .await;
    let hub = Setup::of(devices()).start(&apple);
    for number in 1..=QUESTIONS {
        hub.ask(number).await;
        // Two of three end soon: some in line, some on their way, some shown.
        if number % 3 != 0 {
            let pushes = hub.pushes.clone();
            tokio::spawn(async move {
                rest(u64::from(number * 7 % 400)).await;
                let reason = yebisu_bell_core::desk::Closed::AnsweredAtTerminal;
                pushes.closed(question(number), reason).await.unwrap();
            });
        }
    }
    let closed = |question: &str| {
        (1..=QUESTIONS)
            .filter(|number| number % 3 != 0)
            .any(|number| push_support::question(number).to_string() == question)
    };
    // Quiet: nothing new for a while.
    let mut last = 0;
    loop {
        rest(700).await;
        let now = apple.seen().len();
        if now == last {
            break;
        }
        last = now;
    }

    let attempts = hub.record.attempts();
    let accepted: HashSet<_> = attempts
        .iter()
        .filter(|attempt| attempt.status == PushStatus::Accepted)
        .map(|attempt| attempt.push.to_string())
        .collect();
    let mut arrived: HashMap<String, Vec<Seen>> = HashMap::new();
    let mut state: HashMap<_, Vec<Seen>> = HashMap::new();
    for push in apple.seen() {
        state
            .entry(of_question(&push))
            .or_default()
            .push(push.clone());
        if accepted.contains(push.text("push")) {
            arrived.entry(push.token.clone()).or_default().push(push);
        }
    }

    // At Apple: about one question first asks, then ends, never back.
    for pushes in state.values() {
        let first_end = pushes.iter().position(|push| push.is("gone"));
        let last_ask = pushes.iter().rposition(|push| push.is("ask"));
        assert!(last_ask.is_some());
        assert!(first_end.is_none_or(|end| Some(end) > last_ask));
    }

    // On the device: whatever the order of arrival, and also when every third
    // push gets lost, nothing that ended comes back, and no open one is ended.
    for number in 1..=DEVICES {
        let mut pushes = arrived.remove(&hex_token(number)).unwrap();
        for salt in 0..20 {
            pushes.sort_by_key(|push| mix(push, salt));
            for (question, kind) in shown(&pushes) {
                let expected = if closed(&question) { "gone" } else { "ask" };
                assert_eq!(kind, expected, "device {number}, question {question}");
            }
            let some: Vec<_> = pushes
                .iter()
                .filter(|push| !mix(push, salt + 100).is_multiple_of(3))
                .cloned()
                .collect();
            for (question, kind) in shown(&some) {
                assert!(closed(&question) || kind == "ask");
            }
        }
    }

    // In the record: every device has a line about every question, and what
    // Apple saw is exactly what was written down.
    assert_eq!(
        attempts
            .iter()
            .filter(|attempt| attempt.attempt > 0)
            .count(),
        apple.seen().len()
            + attempts
                .iter()
                .filter(|attempt| { attempt.attempt > 0 && attempt.status == PushStatus::Skipped })
                .count()
    );
    for device in devices() {
        for number in 1..=QUESTIONS {
            let own: Vec<_> = attempts
                .iter()
                .filter(|attempt| attempt.device == device.device)
                .filter(|attempt| attempt.question == Some(question(number)))
                .collect();
            let told = own.iter().any(|attempt| {
                attempt.purpose == PushPurpose::Ask
                    && matches!(attempt.status, PushStatus::Accepted | PushStatus::Skipped)
            });
            assert!(told || number % 3 != 0, "question {number}: {own:?}");
            assert!(!own.is_empty(), "question {number} vanished");
        }
    }
    let skipped = attempts
        .iter()
        .filter(|attempt| attempt.status == PushStatus::Skipped)
        .count();
    println!("{} requests, {skipped} skipped", apple.seen().len());
    assert!(
        skipped > 0,
        "the schedule had no question that ended in line"
    );
}
