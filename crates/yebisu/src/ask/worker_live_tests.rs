//! The worker against a real herdr-core (docs/answer-deck.md). Opt in with
//! `YEBISU_HERDR_CORE_TEST_BINARY=/path/to/herdr-core TMPDIR=<short dir>
//! cargo test -p yebisu ask_live -- --ignored --test-threads=1`. The core is
//! one server of the private fleet of `core/space_fleet.rs`, reached through
//! `hc connect` as the iPad reaches it; only that server is ever ended.
use super::*;
use crate::{
    ask::{
        book::Snapshot,
        ledger::{Drawn, State},
        model::Reply,
        test_support::{digest_of, permission, settled},
    },
    core::space_fleet::Fleet,
};
use serde_json::{Value, json};

const SESSION: &str = "test-ask";
const MARK: &str = "0123456789abcdef0123456789abcdef";
const BOUND: Duration = Duration::from_secs(20);

struct Deck {
    book: Book,
    link: Link,
}

fn deck(fleet: &mut Fleet, book: Book) -> Deck {
    let backend = fleet.bridge(SESSION);
    let journal = Journal::start(None);
    let link = Link::start(
        Plan::new(true),
        book.clone(),
        journal,
        move || Ok(backend),
        || {},
    )
    .unwrap_or_else(|e| panic!("worker: {e}"));
    link.set_open(true);
    Deck { book, link }
}

/// The helper's side: another client of the same core.
fn helper(fleet: &mut Fleet, name: &str, value: &Value) -> u64 {
    let backend = fleet.bridge(SESSION);
    let version = backend
        .core()
        .doc_get(name)
        .unwrap_or_else(|e| panic!("get: {e}"))
        .version;
    backend
        .core()
        .doc_set(name, value, version)
        .unwrap_or_else(|e| panic!("set: {e}"))
}

fn there(fleet: &mut Fleet, slot: u8) -> (Value, u64) {
    let doc = fleet
        .bridge(SESSION)
        .core()
        .doc_get(&slot_name(slot))
        .unwrap_or_else(|e| panic!("get: {e}"));
    (doc.value, doc.version)
}

impl Deck {
    fn wait(&self, what: &str, want: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let deadline = Instant::now() + BOUND;
        loop {
            let latest = self.book.since(&mut 0).unwrap_or_default();
            if want(&latest) {
                return latest;
            }
            assert!(Instant::now() < deadline, "no {what}: {latest:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn drawn(&self, slot: u8) -> Drawn {
        let snapshot = self.wait("card", |s| {
            s.boot.is_some() && s.slots.get(&slot).is_some_and(|s| s.card().is_some())
        });
        let read = &snapshot.slots[&slot];
        Drawn {
            host: "live".into(),
            boot: snapshot.boot.clone().unwrap_or_else(|| panic!("boot")),
            slot,
            version: read.version,
            id: read.id().unwrap_or_default().into(),
            digest: read
                .card()
                .map(|card| card.digest.clone())
                .unwrap_or_default(),
        }
    }

    fn answer(&self, drawn: &Drawn) -> u64 {
        let raw = permission(1, "npm test")["card"]
            .as_str()
            .unwrap_or_default()
            .into();
        let reply = Reply::choice("allow", None);
        let ticket = self
            .book
            .queue(MARK.into(), raw, drawn.clone(), reply)
            .unwrap_or_else(|| panic!("queue"));
        assert!(self.link.answer(ticket));
        ticket
    }

    fn until(&self, ticket: u64, state: &State) {
        self.wait(&format!("{state:?}"), |s| {
            s.answers
                .iter()
                .any(|entry| entry.ticket == ticket && entry.state == *state)
        });
    }
}

#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn ask_live_an_answer_reaches_the_helper() {
    let mut fleet = Fleet::start();
    fleet.add(SESSION);
    let question = permission(1, "npm test");
    let version = helper(&mut fleet, &slot_name(7), &question);
    let live = deck(&mut fleet, Book::default());
    let drawn = live.drawn(7);
    assert_eq!(drawn.version, version);
    let ticket = live.answer(&drawn);
    live.until(ticket, &State::Sent);
    let (value, answered) = there(&mut fleet, 7);
    assert_eq!(answered, version + 1);
    assert_eq!(value["state"], "answered");
    assert_eq!(value["answer"], json!({"choice": "allow"}));
    assert_eq!(value["shown_digest"], digest_of(&question));
    helper(
        &mut fleet,
        &slot_name(7),
        &settled(1, "received", Some(MARK)),
    );
    live.until(ticket, &State::Received);
    helper(
        &mut fleet,
        &slot_name(7),
        &settled(1, "applied", Some(MARK)),
    );
    live.until(ticket, &State::Applied);
}

#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn ask_live_a_changed_or_closed_question_gets_nothing() {
    let mut fleet = Fleet::start();
    fleet.add(SESSION);
    let live = deck(&mut fleet, Book::default());
    for (slot, next) in [
        (1, permission(1, "rm -rf ~")),
        (2, permission(9, "npm test")),
        (3, settled(1, "answered", None)),
        (4, Value::Null),
    ] {
        helper(&mut fleet, &slot_name(slot), &permission(1, "npm test"));
        let drawn = live.drawn(slot);
        helper(&mut fleet, &slot_name(slot), &next);
        let ticket = live.answer(&drawn);
        live.until(ticket, &State::Changed);
        let (value, version) = there(&mut fleet, slot);
        assert_eq!((value, version), (next, drawn.version + 1), "slot {slot}");
    }
}

#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn ask_live_a_card_of_the_connection_before_a_restart_is_not_answerable() {
    let mut fleet = Fleet::start();
    fleet.add(SESSION);
    helper(&mut fleet, &slot_name(7), &permission(1, "npm test"));
    let first = deck(&mut fleet, Book::default());
    let old = first.drawn(7);
    fleet.restart(SESSION);
    first.wait("lost link", |s| s.boot.is_none());
    let second = deck(&mut fleet, first.book.clone());
    // The core keeps its id, the slot and its version over a restart.
    let new = second.drawn(7);
    assert_eq!((&new.boot.core, new.version), (&old.boot.core, old.version));
    let ticket = second.answer(&old);
    second.until(ticket, &State::NotSent(NotSent::OldLink));
    assert_eq!(there(&mut fleet, 7).0["state"], "open");
    let ticket = second.answer(&new);
    second.until(ticket, &State::Sent);
}

#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn ask_live_an_answer_nobody_took_is_taken_back() {
    let mut fleet = Fleet::start();
    fleet.add(SESSION);
    let question = permission(1, "npm test");
    helper(&mut fleet, &slot_name(7), &question);
    let live = deck(&mut fleet, Book::default());
    let ticket = live.answer(&live.drawn(7));
    live.until(ticket, &State::Late);
    assert!(live.link.take_back(ticket));
    live.until(ticket, &State::TakenBack);
    assert_eq!(there(&mut fleet, 7).0, question, "byte for byte");
}

#[test]
#[ignore = "needs YEBISU_HERDR_CORE_TEST_BINARY"]
fn ask_live_an_answer_of_an_earlier_run_is_fenced() {
    let mut fleet = Fleet::start();
    fleet.add(SESSION);
    let question = permission(1, "npm test");
    helper(&mut fleet, &slot_name(7), &question);
    let first = deck(&mut fleet, Book::default());
    let drawn = first.drawn(7);
    let boot = Boot {
        core: drawn.boot.core.clone(),
        link: 0,
    };
    let book = Book::default();
    book.adopt([journal::Unfinished {
        answer_id: MARK.into(),
        drawn: Drawn {
            boot,
            ..drawn.clone()
        },
        choice: "allow".into(),
        received: false,
    }]);
    let second = deck(&mut fleet, book);
    second.wait("the fence", |s| {
        s.answers
            .iter()
            .any(|entry| entry.state == State::NotSent(NotSent::LinkLost))
    });
    assert_eq!(there(&mut fleet, 7), (question, drawn.version + 1));
    // The old write would name a version that is gone.
    let ticket = first.answer(&drawn);
    first.until(ticket, &State::Changed);
}
