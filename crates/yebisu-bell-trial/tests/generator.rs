//! Random schedules: possible, varied, and the same for the same seed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use yebisu_bell_trial::generate::{schedule, wide};
use yebisu_bell_trial::rng::Rng;
use yebisu_bell_trial::schedule::Step;
use yebisu_bell_trial::wire::frame::{hex, sha256};

#[test]
fn every_schedule_can_be_carried_out() {
    for number in 0..2000 {
        let schedule = schedule("check", number, true);
        schedule.check().unwrap();
        assert!(!schedule.steps.is_empty());
        // What is written down can be read again.
        let text = serde_json::to_string(&schedule).unwrap();
        yebisu_bell_trial::schedule::Schedule::parse(&text, "again").unwrap();
    }
}

#[test]
fn wide_schedules_have_two_hosts_and_can_be_carried_out() {
    let mut kinds = BTreeSet::new();
    for number in 0..1000 {
        let schedule = wide::schedule("wide", number, true);
        schedule.check().unwrap();
        let text = serde_json::to_string(&schedule).unwrap();
        for word in [
            "\"linked\":true,\"prompt\"",
            "\"tool\":\"turn\"",
            "\"do\":\"endorse\"",
            "\"do\":\"restart_linked\"",
            "\"how\":\"cut\"",
            "\"how\":\"freeze\"",
            "\"how\":\"mend\"",
            "\"how\":\"other_hub\"",
        ] {
            if text.contains(word) {
                kinds.insert(word);
            }
        }
    }
    assert_eq!(kinds.len(), 8, "{kinds:?}");
}

#[test]
fn a_seed_fixes_the_schedules() {
    let text = |seed, number| serde_json::to_string(&schedule(seed, number, false)).unwrap();
    assert_eq!(text("a", 3), text("a", 3));
    assert_ne!(text("a", 3), text("b", 3));
    assert_ne!(text("a", 3), text("a", 4));
    // Sealed runs are repeated from their seed later, also by a newer build.
    // Whoever changes the generator breaks old commitments and must say so.
    let all: String = (0..50).map(|number| text("fixed", number)).collect();
    assert_eq!(hex(&sha256(all.as_bytes())), GENERATOR);
}

const GENERATOR: &str = "534c9f5757479c6923ca85428e32a1de2d4e851c356175c42f7034ae7f5b752c";

#[test]
fn all_kinds_of_steps_occur() {
    let mut kinds = BTreeSet::new();
    for number in 0..500 {
        for step in schedule("kinds", number, true).steps {
            let value = serde_json::to_value(&step).unwrap();
            kinds.insert(value["do"].as_str().unwrap().to_owned());
            if let Step::Together { steps } = step {
                assert!(!steps.is_empty());
            }
        }
    }
    for kind in [
        "apple",
        "ask",
        "burst",
        "clock",
        "expire",
        "forged_push",
        "hold",
        "malformed",
        "pause",
        "press",
        "probe",
        "receipts",
        "release",
        "report",
        "restart",
        "revoke",
        "send",
        "terminal",
        "together",
        "token",
    ] {
        assert!(kinds.contains(kind), "{kind}");
    }
}

#[test]
fn numbers_stay_in_their_range() {
    let mut rng = Rng::new("range", 0);
    let mut seen = BTreeSet::new();
    for _ in 0..1000 {
        seen.insert(rng.below(6));
        assert!((-3..=3).contains(&rng.between(-3, 3)));
    }
    assert_eq!(seen, (0..6).collect());
    assert_eq!(rng.below(0), 0);
    assert_eq!(rng.pick::<u8>(&[]), None);
}
