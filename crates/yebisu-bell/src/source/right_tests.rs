#![allow(clippy::unwrap_used)]

use super::*;
use crate::testing::Paired;

const SOON: Duration = Duration::from_secs(5);

#[tokio::test(start_paused = true)]
async fn nothing_begins_for_a_device_that_was_removed() {
    let paired = Paired::new();
    let right = paired.right(Paired::DEVICE);
    assert!(right.holds());
    right.act().unwrap().over();
    paired.remove(Paired::DEVICE);
    assert!(!right.holds() && right.act().is_none());
    // Nor does the try count as something that is under way.
    assert!(paired.rests(SOON).await);
}

#[tokio::test(start_paused = true)]
async fn a_removal_waits_for_what_had_begun() {
    let paired = Paired::new();
    let right = paired.right(Paired::DEVICE);
    let (first, second) = (right.act().unwrap(), right.act().unwrap());
    let other = paired.right(Paired::OTHER).act().unwrap();
    // Nobody waits for a device that stays.
    assert!(paired.rests(SOON).await);
    paired.remove(Paired::DEVICE);
    assert!(!paired.rests(SOON).await);
    first.over();
    assert!(!paired.rests(SOON).await);
    let roster = paired.list.subscribe();
    let (rest, ()) = tokio::join!(
        tokio::time::timeout(SOON, paired.acts.rest(&roster)),
        async { second.over() }
    );
    assert!(rest.is_ok());
    drop(other);
}

/// A program that stood still may have it and do it later.
#[tokio::test(start_paused = true)]
async fn what_ended_without_a_word_counts_for_a_while() {
    let paired = Paired::new();
    let right = paired.right(Paired::DEVICE);
    drop(right.act().unwrap());
    // Another one that is well over says nothing about the first.
    right.act().unwrap().over();
    paired.remove(Paired::DEVICE);
    assert!(!paired.rests(SOON).await);
    assert!(paired.rests(UNHEARD).await);
}
