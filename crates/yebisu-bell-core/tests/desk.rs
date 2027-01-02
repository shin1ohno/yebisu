//! The desk under attack: `desk/model.rs` walks at random, the tests here name
//! the single cases that matter most.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "desk/model.rs"]
mod model;
#[path = "desk/shapes.rs"]
mod shapes;
mod support;

use model::Walk;
use serde_json::json;
use support::{Device, answer, approval, question, request};
use yebisu_bell_core::{
    Error,
    card::{Card, Draft},
    desk::{Closed, Decision, Desk, HandOver, Held, MAX_CLOSED, MAX_DECIDED, MAX_OPEN, Outcome},
    framed,
    id::{DeviceId, QuestionId, RequestId},
    trust::Level,
};

/// 24,000 steps in four walks, on four threads because signatures are slow.
#[test]
fn random_walks_agree_with_a_simple_model() {
    let walks: Vec<_> = [1, 20_261_224, 0xdead_beef, u64::MAX]
        .map(|seed| {
            std::thread::spawn(move || {
                let mut walk = Walk::new(seed);
                for _ in 0..6_000 {
                    walk.step();
                }
                walk.tally
            })
        })
        .into_iter()
        .map(|walk| walk.join().unwrap())
        .collect();
    // Without these the walks would prove nothing.
    for (outcome, least) in [
        ("commit", 400),
        ("in progress", 50),
        ("Applied", 25),
        ("Lost", 25),
        ("Unknown", 25),
        ("Closed(Answered)", 50),
        ("Closed(AnsweredAtTerminal)", 50),
        ("Closed(Expired)", 50),
        ("Closed(Withdrawn)", 50),
        ("Closed(UnknownQuestion)", 50),
        ("Changed", 100),
        ("NotOffered", 100),
        ("NeedsMoreTrust", 100),
        ("Unauthorized", 100),
        ("Malformed", 100),
    ] {
        let count: usize = walks
            .iter()
            .filter_map(|tally| tally.decisions.get(outcome))
            .sum();
        assert!(count >= least, "only {count} times {outcome}");
    }
    let most = walks.iter().map(|tally| tally.most_waiting).max();
    assert_eq!(most, Some(MAX_OPEN));
}

fn number(number: usize) -> [u8; 16] {
    u128::try_from(number).unwrap().to_be_bytes()
}

fn numbered(id: usize) -> Card {
    Draft {
        question: QuestionId::from_bytes(number(id)),
        ..approval()
    }
    .finish()
    .unwrap()
}

/// A desk with one open question, and the owner's phone.
fn waiting() -> (Desk, Card, Device) {
    let card = approval().finish().unwrap();
    let mut desk = Desk::new();
    desk.open(card.clone(), 1_000).unwrap();
    (desk, card, Device::new("phone", true))
}

fn commits(decision: &Decision) -> bool {
    matches!(decision, Decision::Commit(_))
}

#[test]
fn the_first_of_two_devices_wins_and_both_hear_the_truth() {
    let (mut desk, card, phone) = waiting();
    let watch = Device::new("watch", false);
    let first = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    let second = watch.sign(answer(&watch, &card, Level::Unlocked, &[&["c2"]]));

    assert!(commits(&desk.decide(&first, Some(&phone.keys), 0)));
    assert_eq!(
        desk.decide(&second, Some(&watch.keys), 0),
        Decision::Final(Outcome::Closed(Closed::Answered))
    );
    assert_eq!(
        desk.decide(&first, Some(&phone.keys), 0),
        Decision::InProgress
    );
    // The hand-over has begun, so nothing else can end the question now.
    assert!(!desk.close(&card.question, Closed::AnsweredAtTerminal));
    assert!(desk.expire(5_000).is_empty());
    assert_eq!(
        desk.settle(&card.question, HandOver::Lost),
        Some(Outcome::Lost)
    );
    assert_eq!(
        desk.decide(&first, Some(&phone.keys), 9_999),
        Decision::Final(Outcome::Lost)
    );
    // What the second device was told stays, although the first one lost.
    assert_eq!(
        desk.decide(&second, Some(&watch.keys), 9_999),
        Decision::Final(Outcome::Closed(Closed::Answered))
    );
    assert_eq!(desk.settle(&card.question, HandOver::Applied), None);
}

#[test]
fn one_press_cannot_say_two_things() {
    let (mut desk, card, phone) = waiting();
    let refused = phone.sign(answer(&phone, &card, Level::Locked, &[&["c1"]]));
    assert_eq!(
        desk.decide(&refused, Some(&phone.keys), 0),
        Decision::Final(Outcome::NeedsMoreTrust)
    );
    // The same request number with other content is not a retry.
    let other = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    assert_eq!(
        desk.decide(&other, Some(&phone.keys), 0),
        Decision::Final(Outcome::Malformed)
    );
    let mut fresh = answer(&phone, &card, Level::Unlocked, &[&["c1"]]);
    fresh.request = request(2);
    assert!(commits(&desk.decide(
        &phone.sign(fresh),
        Some(&phone.keys),
        0
    )));
}

/// Two identical prompts are two questions: the digest covers the identifier.
#[test]
fn an_answer_never_reaches_an_identical_question() {
    let (mut desk, card, phone) = waiting();
    let twin = Draft {
        question: question(2),
        ..approval()
    };
    let twin = twin.finish().unwrap();
    desk.open(twin.clone(), 1_000).unwrap();
    assert!(desk.close(&card.question, Closed::AnsweredAtTerminal));

    let late = answer(&phone, &card, Level::Unlocked, &[&["c1"]]);
    assert_eq!(
        desk.decide(&phone.sign(late.clone()), Some(&phone.keys), 0),
        Decision::Final(Outcome::Closed(Closed::AnsweredAtTerminal))
    );
    let mut moved = late;
    moved.question = twin.question;
    moved.request = request(2);
    assert_eq!(
        desk.decide(&phone.sign(moved), Some(&phone.keys), 0),
        Decision::Final(Outcome::Changed)
    );
    assert!(desk.is_open(&twin.question));
}

#[test]
fn a_question_expires_at_its_time_and_not_before() {
    let (mut desk, card, phone) = waiting();
    assert!(desk.expire(999).is_empty());
    let late = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    assert_eq!(
        desk.decide(&late, Some(&phone.keys), 1_000),
        Decision::Final(Outcome::Closed(Closed::Expired))
    );
    assert_eq!(desk.closed(&card.question), Some(Closed::Expired));
}

/// Regression: an answer used to swallow the expiry of every question, so the
/// caller never recorded it, never replaced the notice and left the hook waiting.
#[test]
fn what_an_answer_finds_expired_is_still_reported_once() {
    let (mut desk, card, phone) = waiting();
    let other = numbered(77);
    desk.open(other.clone(), 500).unwrap();
    let late = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    desk.decide(&late, Some(&phone.keys), 2_000);
    assert_eq!(desk.expire(2_000), [card.question, other.question]);
    assert!(desk.expire(2_000).is_empty());
}

/// Regression: a hand-over that hung while other presses came in was forgotten,
/// and its own retry then heard "too late" instead of what became of it.
#[test]
fn a_press_in_progress_is_never_forgotten() {
    let (mut desk, card, phone) = waiting();
    let press = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    assert!(commits(&desk.decide(&press, Some(&phone.keys), 0)));
    for id in 0..3 * MAX_DECIDED {
        let request = RequestId::from_bytes(number(id));
        desk.restore(
            DeviceId::from_bytes([9; 16]),
            request,
            [0; 32],
            Outcome::Applied,
        );
        assert!(desk.held().decided <= MAX_DECIDED);
    }
    assert_eq!(
        desk.decide(&press, Some(&phone.keys), 0),
        Decision::InProgress
    );
    desk.settle(&card.question, HandOver::Applied);
    assert_eq!(
        desk.decide(&press, Some(&phone.keys), 0),
        Decision::Final(Outcome::Applied)
    );
}

#[test]
fn a_restart_keeps_the_first_result() {
    let (_, card, phone) = waiting();
    let press = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    let content = framed::sha256(&press.signed_bytes());
    let mut desk = Desk::new();
    desk.restore(press.device, press.request, content, Outcome::Unknown);
    assert_eq!(
        desk.decide(&press, Some(&phone.keys), 0),
        Decision::Final(Outcome::Unknown)
    );
}

/// The link broke behind the press, and its phone was revoked before the hub
/// could ask for the result again.
#[test]
fn a_revoked_device_does_not_change_what_its_press_did() {
    let (mut desk, card, phone) = waiting();
    let press = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    assert!(commits(&desk.decide(&press, Some(&phone.keys), 0)));
    assert_eq!(desk.decide(&press, None, 0), Decision::InProgress);
    desk.settle(&card.question, HandOver::Applied);
    let applied = Decision::Final(Outcome::Applied);
    assert_eq!(desk.decide(&press, None, 0), applied);
    // Only this very press. Everything else of it is a stranger's.
    let mut other = answer(&phone, &card, Level::Unlocked, &[&["c2"]]);
    other.request = press.request;
    let unauthorized = Decision::Final(Outcome::Unauthorized);
    assert_eq!(desk.decide(&phone.sign(other), None, 0), unauthorized);
}

/// Whoever is not paired can neither fill the memory nor use up a number.
#[test]
fn a_stranger_leaves_no_trace() {
    let (mut desk, card, phone) = waiting();
    let stranger = Device::new("stranger", true);
    let before = desk.held();
    let mut forged = answer(&phone, &card, Level::Unlocked, &[&["c1"]]);
    forged = stranger.sign(forged);
    for keys in [None, Some(&phone.keys)] {
        assert_eq!(
            desk.decide(&forged, keys, 0),
            Decision::Final(Outcome::Unauthorized)
        );
    }
    let mut malformed = forged.clone();
    malformed.v = 0;
    assert_eq!(
        desk.decide(&malformed, Some(&phone.keys), 0),
        Decision::Final(Outcome::Malformed)
    );
    assert_eq!(desk.held(), before);
    let real = phone.sign(answer(&phone, &card, Level::Unlocked, &[&["c1"]]));
    assert!(commits(&desk.decide(&real, Some(&phone.keys), 0)));
}

#[test]
fn every_memory_has_its_bound() {
    let mut desk = Desk::new();
    for id in 0..MAX_OPEN {
        desk.open(numbered(id), 10).unwrap();
    }
    assert_eq!(
        desk.open(numbered(MAX_OPEN), 10),
        Err(Error::Size("open questions"))
    );
    assert_eq!(desk.withdraw_all().len(), MAX_OPEN);
    assert_eq!(desk.open_cards().count(), 0);

    // Closed questions are explained until 1,024 newer ones have closed.
    for id in 0..=MAX_CLOSED {
        let card = numbered(10_000 + id);
        desk.open(card.clone(), 10).unwrap();
        assert!(desk.open(card.clone(), 10).is_err());
        assert!(desk.close(&card.question, Closed::Withdrawn));
        assert!(desk.open(card, 10).is_err(), "closed never reopens");
    }
    let explained = |id| desk.closed(&QuestionId::from_bytes(number(id)));
    assert_eq!(explained(10_000), Some(Closed::UnknownQuestion));
    assert_eq!(explained(10_001), Some(Closed::Withdrawn));
    assert_eq!(
        desk.held(),
        Held {
            waiting: 0,
            closed: MAX_CLOSED,
            ..Held::default()
        }
    );
}

/// Only a caller that never asks can fill this list; it still has an end.
#[test]
fn unreported_expiries_are_bounded() {
    let (mut desk, card, phone) = waiting();
    for round in 0..6_u8 {
        for id in 0..200 {
            desk.open(numbered(1_000 * usize::from(round) + id + 1), 0)
                .unwrap();
        }
        let mut press = answer(&phone, &card, Level::Locked, &[&["c1"]]);
        press.request = request(round);
        desk.decide(&phone.sign(press), Some(&phone.keys), 0);
    }
    assert_eq!(desk.held().unreported, MAX_CLOSED);
    assert_eq!(desk.expire(0).len(), MAX_CLOSED);
}

#[test]
fn a_card_that_breaks_the_contract_is_not_opened() {
    let mut card = approval().finish().unwrap();
    card.body.push('!');
    assert_eq!(Desk::new().open(card, 1), Err(Error::Digest));
}

/// The words of a result as the devices and the record read them.
#[test]
fn outcomes_have_their_wire_form() {
    for (outcome, wire) in [
        (Outcome::Applied, json!({"result": "applied"})),
        (Outcome::Started, json!({"result": "started"})),
        (Outcome::Lost, json!({"result": "lost"})),
        (Outcome::Unknown, json!({"result": "unknown"})),
        (Outcome::Changed, json!({"result": "changed"})),
        (Outcome::NotOffered, json!({"result": "not_offered"})),
        (
            Outcome::NeedsMoreTrust,
            json!({"result": "needs_more_trust"}),
        ),
        (Outcome::Unauthorized, json!({"result": "unauthorized"})),
        (Outcome::Malformed, json!({"result": "malformed"})),
        (
            Outcome::HostUnreachable,
            json!({"result": "host_unreachable"}),
        ),
        (
            Outcome::Closed(Closed::AnsweredAtTerminal),
            json!({"result": "closed", "detail": "answered_at_terminal"}),
        ),
        (
            Outcome::Closed(Closed::UnknownQuestion),
            json!({"result": "closed", "detail": "unknown_question"}),
        ),
    ] {
        assert_eq!(serde_json::to_value(outcome).unwrap(), wire);
        assert_eq!(serde_json::from_value::<Outcome>(wire).unwrap(), outcome);
    }
    // The contract writes `"detail": null` where there is none.
    let with_null = json!({"result": "applied", "detail": null, "now_ms": 5});
    assert_eq!(
        serde_json::from_value::<Outcome>(with_null).unwrap(),
        Outcome::Applied
    );
}
