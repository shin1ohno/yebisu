#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the planner with made-up histories: questions open and close and
//! tokens change while Apple fails, hangs up and keeps silent. Then all is well
//! again, and every device must know exactly what is open.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use push_support::*;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

const QUESTIONS: u16 = 40;

/// Repeatable random numbers (xorshift); the seed names a history.
#[derive(Clone)]
struct Dice(u64);

impl Dice {
    fn throw(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % sides
    }
}

/// Pushes that a device may have got, as (question, kind, seq, answered well).
type Arrivals = Arc<Mutex<Vec<(String, String, u64, bool)>>>;

async fn history(seed: u64) {
    let arrivals = Arrivals::default();
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let (log, mut fate) = (arrivals.clone(), dice.clone());
    let apple = Apple::start(move |push| {
        let after = Duration::from_millis(fate.throw(60));
        let act = match fate.throw(10) {
            0 => say(500, ""),
            1 => say(429, r#"{"reason":"TooManyRequests"}"#),
            2 => Act::Silence,
            3 => Act::HangUp,
            _ => Act::Say {
                status: 200,
                body: "",
                after,
            },
        };
        note(&log, push, &act);
        act
    })
    .await;
    let mut setup = Setup::of(vec![device(1)]);
    setup.timing.attempt = Duration::from_millis(150);
    let hub = setup.start(&apple);
    let mut open = HashSet::new();
    for number in 1..=QUESTIONS {
        hub.ask(number).await;
        open.insert(number);
        rest(dice.throw(40)).await;
        if dice.throw(3) > 0 {
            let mut waiting: Vec<_> = open.iter().copied().collect();
            waiting.sort_unstable();
            let side = u64::try_from(waiting.len()).unwrap();
            let chosen = waiting[usize::try_from(dice.throw(side)).unwrap()];
            open.remove(&chosen);
            hub.close(chosen).await;
        }
        if dice.throw(8) == 0 {
            let mut again = device(1);
            again.registered_ms = u64::from(number) + 1;
            again.alert = Some(token(0x40 + u8::try_from(dice.throw(4)).unwrap()));
            hub.devices.send_replace(vec![again].into());
        }
    }
    let log = arrivals.clone();
    apple.script(move |push| {
        note(&log, push, &ok());
        ok()
    });
    // Longer than the pause between two rounds, twice.
    rest(1_500).await;
    let arrivals = arrivals.lock().unwrap().clone();
    for number in 1..=QUESTIONS {
        let own: Vec<_> = arrivals
            .iter()
            .filter(|(about, ..)| *about == question(number).to_string())
            .collect();
        let what = format!("history {seed}, question {number}: {own:?}");
        let last = own.iter().max_by_key(|(_, _, seq, _)| *seq);
        if open.contains(&number) {
            assert!(own.iter().all(|(_, kind, ..)| kind == "ask"), "{what}");
            assert!(own.iter().any(|(.., well)| *well), "{what}");
        } else if let Some((_, kind, _, well)) = last {
            assert!(kind == "gone" && *well, "{what}");
        }
    }
}

fn note(arrivals: &Arrivals, push: &Seen, act: &Act) {
    let well = matches!(act, Act::Say { status: 200, .. });
    if well || matches!(act, Act::Silence | Act::HangUp) {
        arrivals.lock().unwrap().push((
            push.text("question").to_owned(),
            push.text("type").to_owned(),
            push.body["seq"].as_u64().unwrap(),
            well,
        ));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whatever_happened_every_device_ends_with_what_is_open() {
    let mut histories = tokio::task::JoinSet::new();
    for seed in 1..=8 {
        histories.spawn(history(seed));
    }
    histories.join_all().await;
}
