#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A full disk from the record to Apple: what the lock screen says when this
//! host stops asking.

#[allow(dead_code)]
mod apns_support;
#[allow(dead_code)]
mod origin_support;
#[allow(dead_code)]
mod push_support;

use apns_support::{Apple, ok};
use origin_support::{FakeClock, Rig, approval, asked};
use std::{os::unix::fs::DirBuilderExt, sync::Arc, time::Duration};
use tokio::sync::oneshot;
use yebisu_bell::{
    origin::OriginEvent,
    source::{Channel, SourceName},
};
use yebisu_bell_core::{desk::Closed, record::PushStatus};

/// Half a minute before the record begins the file of January 2027.
const LAST_OF_MONTH: u64 = 1_798_761_570_000;
const NEXT_FILE: &str = "record/2027-01.jsonl";

/// Passes one event of the origin on, as the hub does.
async fn pass_on(rig: &mut Rig, hub: &push_support::Hub) -> Option<Closed> {
    match rig.event().await {
        OriginEvent::Asked { card, .. } => {
            let card = Arc::new(*card);
            hub.pushes.asked(card, Duration::ZERO).await.unwrap();
            None
        }
        OriginEvent::Closed {
            question, reason, ..
        } => {
            hub.pushes.closed(question, reason).await.unwrap();
            Some(reason)
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_end_of_the_reserve_is_told_although_its_use_was() {
    let setup = origin_support::Setup {
        clock: FakeClock::at(LAST_OF_MONTH),
        ..Default::default()
    };
    setup.temp.state();
    let folder = |name: &str| {
        let mut private = std::fs::DirBuilder::new();
        private.recursive(true).mode(0o700);
        private.create(setup.temp.path().join(name)).unwrap();
    };
    // Nothing can be kept in reserve, as on a disk with little room.
    folder("record/reserve");
    let next = setup.temp.path().join(NEXT_FILE);
    let clock = setup.clock.clone();
    let mut rig = setup.start();
    rig.snapshot().await;
    let apple = Apple::start(|_| ok()).await;
    let mut planner = push_support::Setup::of(vec![push_support::device(1)]);
    planner.clock = clock.clone();
    let hub = planner.start(&apple);

    rig.poke().await;
    assert_eq!(pass_on(&mut rig, &hub).await, None);
    let low = apple.count(1).await.remove(0);
    hub.record.until(|attempts| attempts.len() == 1).await;
    // From here on not one line can be written.
    std::fs::create_dir(next).unwrap();
    clock.advance(60_000);
    let (channel, _answer) = oneshot::channel();
    let (episode, channel) = (rig.episode(), Channel::Once(channel));
    let question = asked(
        SourceName::ClaudeHook,
        episode,
        None,
        approval("ls"),
        channel,
    );
    rig.send(question).await;
    assert!(pass_on(&mut rig, &hub).await.is_some());
    assert_eq!(pass_on(&mut rig, &hub).await, None);

    let pushes = apple.count(3).await;
    let alerts: Vec<_> = pushes.iter().filter(|push| push.is("ask")).collect();
    assert_eq!(alerts.len(), 2);
    assert_ne!(alerts[0].text("question"), alerts[1].text("question"));
    assert_eq!(alerts[0].text("question"), low.text("question"));
    let attempts = hub.record.until(|attempts| attempts.len() == 3).await;
    let accepted = |(_, status): &(u8, PushStatus)| *status == PushStatus::Accepted;
    assert!(push_support::statuses(&attempts).iter().all(accepted));
}
