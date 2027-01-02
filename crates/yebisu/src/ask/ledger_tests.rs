//! One answer's way, without a connection: what each reading makes of it.
use super::*;
use crate::ask::test_support::{digest_of, id, permission, settled, with_question};

const MARK: &str = "0123456789abcdef0123456789abcdef";

fn boot(link: u64) -> Boot {
    Boot {
        core: "c0ffee".into(),
        link,
    }
}

fn question() -> Value {
    permission(1, "ls")
}

fn drawn() -> Drawn {
    Drawn {
        host: "pro-dev".into(),
        boot: boot(1),
        slot: 7,
        version: 3,
        id: id(1),
        digest: digest_of(&question()),
    }
}

fn queued() -> Ledger {
    let mut ledger = Ledger::default();
    let raw = question()["card"].as_str().unwrap_or_default().into();
    assert!(ledger.queue(1, MARK.into(), raw, drawn(), Reply::choice("allow", None)));
    ledger
}

/// A ledger whose one answer was handed out and written as `wrote`.
fn written(wrote: Wrote, now: Instant) -> Ledger {
    let mut ledger = queued();
    assert!(ledger.begin(1, &boot(1)).is_some());
    ledger.wrote(1, wrote, now);
    ledger
}

fn answered() -> Value {
    document(&Task {
        answer_id: MARK.into(),
        drawn: drawn(),
        reply: Reply::choice("allow", None),
    })
}

fn state(ledger: &Ledger) -> State {
    ledger.entries()[0].state
}

fn read(ledger: &mut Ledger, link: u64, value: &Value, version: u64, now: Instant) -> State {
    ledger.observe(&boot(link), 7, &parse::slot(value, version), now, now);
    state(ledger)
}

#[test]
fn an_answer_is_handed_out_once_and_only_to_its_own_connection() {
    let mut ledger = queued();
    assert!(ledger.begin(1, &boot(1)).is_some());
    assert!(ledger.begin(1, &boot(1)).is_none(), "handed out twice");
    let mut ledger = queued();
    assert!(ledger.begin(1, &boot(2)).is_none(), "another connection");
    assert_eq!(state(&ledger), State::NotSent(NotSent::OldLink));
    assert!(ledger.begin(1, &boot(1)).is_none(), "settled");
}

#[test]
fn a_question_has_one_answer_on_its_way_in_whatever_slot_it_stands() {
    let mut ledger = queued();
    let again = |ledger: &mut Ledger, ticket| {
        let drawn = Drawn {
            slot: 9,
            version: 1,
            ..drawn()
        };
        ledger.queue(ticket, "b".repeat(32), "".into(), drawn, Reply::default())
    };
    assert!(!again(&mut ledger, 2));
    ledger.link_lost(&boot(1));
    assert!(again(&mut ledger, 3), "the first was not sent");
}

#[test]
fn the_hosts_record_moves_an_answer_on() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Accepted, now);
    assert_eq!(read(&mut ledger, 1, &answered(), 4, now), State::Sent);
    let mut received = settled(1, "received", Some(MARK));
    received["shown_digest"] = drawn().digest.into();
    assert_eq!(read(&mut ledger, 1, &received, 5, now), State::Received);
    assert!(!ledger.tick(now + DELIVERY), "it was delivered");
    let applied = settled(1, "applied", Some(MARK));
    assert_eq!(read(&mut ledger, 1, &applied, 6, now), State::Applied);
    assert_eq!(ledger.entries()[0].confirmed, Some(drawn().digest));
    ledger.remove(1);
    assert!(ledger.entries().is_empty());
}

#[test]
fn only_the_own_mark_means_the_own_answer() {
    let now = Instant::now();
    let other = "f".repeat(32);
    for state in ["answered", "received", "applied", "superseded"] {
        // The same choice for the same question, by another device or by the
        // terminal.
        for mark in [Some(other.as_str()), None] {
            for wrote in [Wrote::Accepted, Wrote::Unknown] {
                let mut ledger = written(wrote, now);
                let read = read(&mut ledger, 1, &settled(1, state, mark), 5, now);
                assert_eq!(read, State::Superseded(Why::Unsaid), "{state} {mark:?}");
                assert!(!ledger.entries()[0].received);
            }
        }
    }
}

#[test]
fn an_answer_that_came_second_did_nothing() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Accepted, now);
    let received = settled(1, "received", Some(MARK));
    assert_eq!(read(&mut ledger, 1, &received, 5, now), State::Received);
    let mut superseded = settled(1, "superseded", Some(MARK));
    superseded["why"] = "terminal".into();
    let end = State::Superseded(Why::Terminal);
    assert_eq!(read(&mut ledger, 1, &superseded, 6, now), end);
    assert!(ledger.entries()[0].received);
}

#[test]
fn nobody_confirms_it_within_five_seconds() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Accepted, now);
    assert!(!ledger.tick(now + DELIVERY - Duration::from_millis(1)));
    assert!(!ledger.entries()[0].can_take_back());
    assert!(ledger.tick(now + DELIVERY));
    assert_eq!(state(&ledger), State::Late);
    // Late is not lost: the helper may still take it.
    let received = settled(1, "received", Some(MARK));
    assert_eq!(read(&mut ledger, 1, &received, 5, now), State::Received);
}

#[test]
fn an_unconfirmed_answer_can_be_taken_back_once() {
    let now = Instant::now();
    let late = || {
        let mut ledger = written(Wrote::Accepted, now);
        ledger.tick(now + DELIVERY);
        let taken = ledger.begin_take_back(1);
        assert_eq!(taken, Some((7, question(), MARK.into())));
        assert_eq!(ledger.begin_take_back(1), None, "once");
        ledger
    };
    let mut ledger = late();
    ledger.took_back(1, true);
    assert_eq!(state(&ledger), State::TakenBack);
    // The helper was faster.
    let mut ledger = late();
    ledger.took_back(1, false);
    let received = settled(1, "received", Some(MARK));
    assert_eq!(read(&mut ledger, 1, &received, 5, now), State::Received);
    // No reply to it: the slot tells.
    let mut ledger = late();
    assert_eq!(read(&mut ledger, 1, &question(), 5, now), State::TakenBack);
}

#[test]
fn a_read_on_the_same_connection_settles_a_lost_reply() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Unknown, now);
    assert_eq!(read(&mut ledger, 1, &answered(), 4, now), State::Sent);
    let mut ledger = written(Wrote::Unknown, now);
    let not_sent = State::NotSent(NotSent::LinkLost);
    assert_eq!(read(&mut ledger, 1, &question(), 3, now), not_sent);
}

#[test]
fn on_another_connection_only_a_fence_settles_an_open_question() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Unknown, now);
    assert!(ledger.to_fence(&boot(1)).is_empty());
    let later = now + Duration::from_secs(3600);
    // No time passed proves that the old write will not land.
    assert_eq!(read(&mut ledger, 2, &question(), 3, later), State::Unknown);
    assert!(ledger.waits_on(&id(1)));
    assert_eq!(ledger.to_fence(&boot(2)), [(1, drawn())]);
    ledger.fenced(1);
    assert_eq!(state(&ledger), State::NotSent(NotSent::LinkLost));
    assert!(ledger.to_fence(&boot(2)).is_empty());
    // It landed after all: no fence is needed.
    let mut ledger = written(Wrote::Unknown, now);
    assert_eq!(read(&mut ledger, 2, &answered(), 4, now), State::Sent);
    // The question says something else now.
    let other = with_question(&question(), |q| q["command"] = "rm x".into());
    let mut ledger = written(Wrote::Unknown, now);
    assert_eq!(read(&mut ledger, 2, &other, 5, now), State::Changed);
}

#[test]
fn an_answer_of_an_earlier_run_is_fenced_and_not_taken_back() {
    let mut ledger = Ledger::default();
    ledger.adopt(4, MARK.into(), drawn(), "allow", false);
    ledger.adopt(5, MARK.into(), drawn(), "allow", false);
    assert_eq!(ledger.entries().len(), 1, "adopted once");
    assert!(ledger.waits_on(&id(1)));
    assert_eq!(ledger.to_fence(&boot(9)).len(), 1);
    let entry = &ledger.entries()[0];
    assert!(entry.is_earlier() && !entry.can_take_back());
}

#[test]
fn a_slot_that_went_on_leaves_the_end_unseen() {
    let now = Instant::now();
    for next in [Value::Null, permission(2, "ls")] {
        let mut ledger = written(Wrote::Accepted, now);
        assert_eq!(read(&mut ledger, 1, &next, 9, now), State::Unseen);
    }
    let mut unreadable = question();
    unreadable["v"] = 9.into();
    let mut ledger = written(Wrote::Accepted, now);
    assert_eq!(read(&mut ledger, 1, &unreadable, 9, now), State::Sent);
}

#[test]
fn the_helper_can_ask_again() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Accepted, now);
    assert_eq!(read(&mut ledger, 1, &question(), 5, now), State::Returned);
}

#[test]
fn the_document_names_the_question_and_drops_its_text() {
    let task = |reply| Task {
        answer_id: MARK.into(),
        drawn: drawn(),
        reply,
    };
    let form = task(Reply::answers(vec![
        Given {
            options: vec![1],
            text: String::new(),
        },
        Given {
            options: vec![0, 1],
            text: "短く".into(),
        },
    ]));
    assert_eq!(
        document(&form),
        json!({"v": 2, "id": id(1), "state": "answered", "answer_id": MARK,
            "shown_digest": drawn().digest, "from": "yebisu",
            "answer": {"choice": "answer", "answers": [
                {"options": [1], "text": ""}, {"options": [0, 1], "text": "短く"}]}})
    );
    let words = Reply::choice("tell", Some("別の方法で".into()));
    assert_eq!(
        document(&task(words))["answer"],
        json!({"choice": "tell", "text": "別の方法で"})
    );
    let read = parse::slot(&answered(), 4);
    let Body::Answered(settled) = read.body else {
        panic!("{read:?}");
    };
    assert_eq!(settled.answer_id.as_deref(), Some(MARK));
    assert_eq!(settled.choice.as_deref(), Some("allow"));
}

/// No reply came to the take-back, and the slot still holds the answer: it
/// can be asked back again. If the first one lands after all, the question
/// was taken back and not returned.
#[test]
fn a_take_back_without_a_reply_can_be_repeated() {
    let now = Instant::now();
    let mut ledger = written(Wrote::Accepted, now);
    ledger.tick(now + DELIVERY);
    assert!(ledger.begin_take_back(1).is_some());
    assert_eq!(read(&mut ledger, 2, &answered(), 4, now), State::Late);
    assert!(ledger.entries()[0].can_take_back());
    assert_eq!(read(&mut ledger, 2, &question(), 5, now), State::TakenBack);
}

/// Another connection read the slot before the write was there.
#[test]
fn a_reading_from_before_the_write_settles_nothing() {
    let before = Instant::now();
    let now = before + Duration::from_secs(1);
    let mut ledger = written(Wrote::Accepted, now);
    let open = parse::slot(&question(), 3);
    ledger.observe(&boot(2), 7, &open, before, now);
    assert_eq!(state(&ledger), State::Sent);
    ledger.observe(&boot(2), 7, &open, now, now);
    assert_eq!(state(&ledger), State::Returned);
}

/// Delivered by an earlier run: only its end is waited for, without a fence.
#[test]
fn a_received_answer_of_an_earlier_run_is_followed_to_its_end() {
    let now = Instant::now();
    let mut ledger = Ledger::default();
    ledger.adopt(4, MARK.into(), drawn(), "allow", true);
    assert_eq!(state(&ledger), State::Received);
    assert!(ledger.to_fence(&boot(9)).is_empty());
    let mut ended = settled(1, "superseded", Some(MARK));
    ended["why"] = "unused".into();
    let end = State::Superseded(Why::Unused);
    assert_eq!(read(&mut ledger, 9, &ended, 8, now), end);
}
