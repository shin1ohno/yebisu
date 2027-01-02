//! A reading belongs to one connection, and the ledger outlives it.
use super::*;
use crate::ask::{
    ledger::State as Answer,
    test_support::{Reading, card, digest_of, id, permission, recommend},
};

fn drawn(reading: &Reading, version: u64) -> Drawn {
    Drawn {
        host: "pro-dev".into(),
        boot: reading.boot.clone(),
        slot: 7,
        version,
        id: id(1),
        digest: digest_of(&permission(1, "ls")),
    }
}

#[test]
fn a_late_reading_of_an_old_connection_changes_nothing() {
    let old = Reading::new(1);
    old.slot(7, &permission(1, "ls"), 1);
    let new = Boot {
        core: "c0ffee".into(),
        link: 2,
    };
    old.book.open(new.clone());
    old.slot(7, &permission(1, "rm -rf ~"), 9);
    old.book.close(&old.boot);
    let snapshot = old.snapshot();
    assert_eq!((snapshot.boot, snapshot.slots.len()), (Some(new), 0));
}

#[test]
fn an_answer_outlives_its_connection() {
    let reading = Reading::new(1);
    reading.slot(7, &permission(1, "ls"), 1);
    let raw = card(&permission(1, "ls")).raw.clone();
    let reply = Reply::choice("allow", None);
    let ticket = reading
        .book
        .queue("a".repeat(32), raw, drawn(&reading, 1), reply)
        .unwrap_or_else(|| panic!("queue"));
    reading.write(ticket, Wrote::Unknown);
    reading.book.close(&reading.boot);
    let snapshot = reading.snapshot();
    assert!(snapshot.slots.is_empty());
    assert_eq!(snapshot.answers[0].state, Answer::Unknown);
    reading.book.done(ticket);
    assert!(reading.snapshot().answers.is_empty());
}

#[test]
fn a_reading_that_changes_nothing_is_not_news() {
    let reading = Reading::new(1);
    reading.slot(7, &permission(1, "ls"), 1);
    let mut seen = 0;
    let first = reading.book.since(&mut seen).map(|s| s.slots[&7].clone());
    assert!(reading.book.since(&mut seen).is_none());
    reading.slot(7, &permission(1, "ls"), 1);
    // The same content keeps its place in memory, so a card is not new.
    let second = reading.snapshot().slots[&7].clone();
    assert!(first.is_some_and(|first| Arc::ptr_eq(&first, &second)));
}

#[test]
fn a_recommendation_is_read_for_every_new_card() {
    let reading = Reading::new(1);
    assert!(!reading.book.wants_recommendation(7), "free");
    let question = permission(1, "ls");
    reading.slot(7, &question, 1);
    assert!(reading.book.wants_recommendation(7));
    reading.recommend(7, &recommend(&question, "allow", "low"));
    assert!(!reading.book.wants_recommendation(7));
    reading.slot(7, &permission(1, "rm x"), 2);
    assert!(reading.book.wants_recommendation(7), "made for other words");
}
