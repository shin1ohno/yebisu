#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review of the Live Activity: activities that never start, start twice, or
//! show a new question late. Ignored tests show a finding.

#[allow(dead_code)] // Shared with the sender's tests.
mod apns_support;
#[allow(dead_code)] // Shared with the planner's tests.
mod push_support;

use apns_support::*;
use push_support::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use yebisu_bell::{
    clock::{Clock, SharedClock, SystemClock},
    push::PushDevice,
};

const HOUR_MS: u64 = 60 * 60 * 1_000;

/// The real clock, moved forward by hand.
struct Moved {
    real: SharedClock,
    by_ms: AtomicU64,
}

impl Moved {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            real: SystemClock::shared(),
            by_ms: AtomicU64::new(0),
        })
    }

    fn pass(&self, ms: u64) {
        self.by_ms.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for Moved {
    fn wall_ms(&self) -> u64 {
        self.real.wall_ms() + self.by_ms.load(Ordering::SeqCst)
    }

    fn mono_ms(&self) -> u64 {
        self.real.mono_ms() + self.by_ms.load(Ordering::SeqCst)
    }
}

/// Can start an activity and has none.
fn ready() -> PushDevice {
    PushDevice {
        activity_start: Some(token(0x11)),
        ..device(1)
    }
}

fn number_of(seen: &[Seen], kind: &str) -> usize {
    seen.iter().filter(|push| push.is(kind)).count()
}

/// The first question came before iOS gave the app a start token. The second
/// one comes long after, and it is news.
#[tokio::test]
#[ignore = "finding: one question without a start token prevents every later start"]
async fn a_new_question_starts_an_activity_although_an_older_one_could_not() {
    let apple = Apple::start(|_| ok()).await;
    let hub = Setup::of(vec![device(1)]).start(&apple);
    hub.ask(1).await;
    apple.count(1).await;
    // Longer than a question is news.
    rest(600).await;
    let mut later = ready();
    later.registered_ms = 2;
    hub.devices.send_replace(vec![later].into());
    rest(100).await;
    for number in 2..=4 {
        hub.ask(number).await;
        rest(600).await;
    }
    assert_eq!(number_of(&apple.seen(), "start"), 1);
}

/// The owner swiped the activity away. Too early for a new one at first, but
/// not eight hours later.
#[tokio::test]
#[ignore = "finding: one question without an activity prevents every later start"]
async fn a_dismissed_activity_comes_back_after_its_time() {
    let apple = Apple::start(|push| {
        if push.is("update") {
            say(410, r#"{"reason":"ExpiredToken"}"#)
        } else {
            ok()
        }
    })
    .await;
    let clock = Moved::new();
    let mut setup = Setup::of(vec![ready()]);
    setup.clock = clock.clone();
    let hub = setup.start(&apple);
    hub.ask(1).await;
    apple.until(|seen| number_of(seen, "start") == 1).await;
    // Its token arrives; the first update finds it dismissed.
    let mut showing = ready();
    showing.activity = running(1, clock.wall_ms());
    hub.devices.send_replace(vec![showing].into());
    hub.ask(2).await;
    apple.until(|seen| number_of(seen, "update") == 1).await;
    rest(100).await;
    hub.ask(3).await;
    rest(600).await;
    assert_eq!(number_of(&apple.seen(), "start"), 1, "too early");
    clock.pass(8 * HOUR_MS);
    hub.ask(4).await;
    rest(1_000).await;
    assert_eq!(number_of(&apple.seen(), "start"), 2);
}

/// The same leftover on a running activity: a question that opened and closed
/// before an update was due makes the next one look old.
#[tokio::test]
#[ignore = "finding: the next question is shown at the pace of quiet changes"]
async fn a_question_after_a_very_short_one_is_urgent() {
    let apple = Apple::start(|_| ok()).await;
    let clock = SystemClock::shared();
    let mut showing = ready();
    showing.activity = running(1, clock.wall_ms());
    let mut setup = Setup::of(vec![showing]);
    setup.pace.activity_settle = Duration::from_millis(200);
    let hub = setup.start(&apple);
    hub.pushes.counts(fleet(1));
    apple.until(|seen| number_of(seen, "update") == 1).await;
    hub.ask(1).await;
    hub.close(1).await;
    rest(1_000).await;
    assert_eq!(number_of(&apple.seen(), "update"), 1);
    hub.ask(2).await;
    let seen = apple.until(|seen| number_of(seen, "update") == 2).await;
    let update = seen.iter().rfind(|push| push.is("update")).unwrap();
    assert_eq!(update.text("question"), question(2).to_string());
    assert_eq!(update.header("apns-priority"), "10");
}

/// Apple took the start and its answer was lost. An alert counts as shown then;
/// a start must too, or the Lock Screen gets a second activity that nothing
/// updates.
#[tokio::test]
#[ignore = "finding: a start whose answer was lost is followed by a second start"]
async fn a_start_of_unknown_fate_is_not_repeated() {
    let mut first = true;
    let apple = Apple::start(move |push| {
        if push.is("start") && std::mem::take(&mut first) {
            Act::Silence
        } else {
            ok()
        }
    })
    .await;
    let mut setup = Setup::of(vec![ready()]);
    setup.timing.attempt = Duration::from_millis(500);
    let hub = setup.start(&apple);
    hub.ask(1).await;
    apple.until(|seen| number_of(seen, "start") == 1).await;
    rest(2_000).await;
    let seen = apple.seen();
    let starts: Vec<_> = seen
        .iter()
        .filter(|push| push.is("start"))
        .map(|push| push.header("apns-id"))
        .collect();
    assert_eq!(starts.len(), 1, "{starts:?}");
}
