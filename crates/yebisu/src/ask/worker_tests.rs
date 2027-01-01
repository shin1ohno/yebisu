//! The worker against the mock core: what is read, and above all what is
//! never written.
use super::*;
use crate::{
    ask::{
        book::Snapshot,
        ledger::{Drawn, State},
        model::Reply,
        test_support::{digest_of, form, id, permission, recommend, settled},
    },
    core_mock::Host,
};
use serde_json::{Value, json};

/// Generous for a loaded shared host; every wait below ends far sooner.
const BOUND: Duration = Duration::from_secs(20);

struct Running {
    book: Book,
    link: Option<Link>,
    backend: CoreBackend,
    seen: u64,
    latest: Snapshot,
}

fn plan() -> Plan {
    Plan {
        owned: false,
        poll_open: Duration::from_secs(60),
        poll: Duration::from_secs(60),
    }
}

fn start_with(host: &Host, book: Book, plan: Plan) -> Running {
    start_recording(host, book, plan, Journal::start(None))
}

fn start_recording(host: &Host, book: Book, plan: Plan, journal: Journal) -> Running {
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let used = backend.clone();
    let link = Link::start(plan, book.clone(), journal, move || Ok(used), || {})
        .unwrap_or_else(|e| panic!("worker: {e}"));
    link.set_open(true);
    Running {
        book,
        link: Some(link),
        backend,
        seen: 0,
        latest: Snapshot::default(),
    }
}

fn start(host: &Host) -> Running {
    start_with(host, Book::default(), plan())
}

impl Running {
    /// The first snapshot with `want`.
    fn wait(&mut self, what: &str, want: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let deadline = Instant::now() + BOUND;
        loop {
            if let Some(snapshot) = self.book.since(&mut self.seen) {
                self.latest = snapshot;
            }
            if want(&self.latest) {
                return self.latest.clone();
            }
            assert!(Instant::now() < deadline, "no {what}: {:?}", self.latest);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Queues an answer; its mark is the slot's number.
    fn queue(&mut self, drawn: &Drawn, choice: &str) -> u64 {
        let raw = self.latest.slots.get(&drawn.slot).and_then(|slot| {
            let card = slot.card().filter(|card| card.digest == drawn.digest);
            card.map(|card| card.raw.clone())
        });
        let reply = Reply::choice(choice, None);
        self.book
            .queue(
                mark(drawn.slot),
                raw.unwrap_or_default(),
                drawn.clone(),
                reply,
            )
            .unwrap_or_else(|| panic!("not queued"))
    }

    /// What a card of `slot` on the screen is drawn from.
    fn drawn(&mut self, slot: u8) -> Drawn {
        let snapshot = self.wait("open slot", |s| {
            s.boot.is_some() && s.slots.get(&slot).is_some_and(|slot| slot.card().is_some())
        });
        let read = &snapshot.slots[&slot];
        let card = read.card().unwrap_or_else(|| panic!("open"));
        Drawn {
            host: "pro-dev".into(),
            boot: snapshot.boot.clone().unwrap_or_else(|| panic!("boot")),
            slot,
            version: read.version,
            id: card.id.clone(),
            digest: card.digest.clone(),
        }
    }

    fn answer(&mut self, drawn: &Drawn, choice: &str) -> u64 {
        let ticket = self.queue(drawn, choice);
        let taken = self.link.as_ref().is_some_and(|link| link.answer(ticket));
        assert!(taken, "the worker takes it");
        ticket
    }

    fn until(&mut self, ticket: u64, state: &State) -> Snapshot {
        self.wait(&format!("{state:?}"), |s| {
            s.answers
                .iter()
                .any(|entry| entry.ticket == ticket && entry.state == *state)
        })
    }
}

fn host_with(slots: &[(u8, Value)]) -> Host {
    let host = Host::default();
    for (slot, value) in slots {
        host.doc()
            .set_named_silent(&slot_name(*slot), value.clone());
    }
    host
}

/// The mark of an answer to `slot`.
fn mark(slot: u8) -> String {
    format!("{slot:032x}")
}

/// No slot of `host` was ever written by the deck.
fn nothing_written(host: &Host) {
    for slot in 0..SLOTS {
        assert_eq!(host.doc().sets_named(&slot_name(slot)), [], "slot {slot}");
    }
}

#[test]
fn an_answer_goes_over_the_drawn_version_and_is_followed_to_its_end() {
    let question = permission(1, "npm test");
    let host = host_with(&[(7, question.clone())]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Sent);
    let sets = host.doc().sets_named(&slot_name(7));
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].1, drawn.version);
    assert_eq!(sets[0].0["id"], question["id"]);
    assert_eq!(sets[0].0["shown_digest"], digest_of(&question));
    assert_eq!(sets[0].0["answer"], json!({"choice": "allow"}));
    assert_eq!(sets[0].0["answer_id"], mark(7));
    let own = mark(7);
    host.doc()
        .set_named(&slot_name(7), settled(1, "received", Some(&own)));
    running.until(ticket, &State::Received);
    host.doc()
        .set_named(&slot_name(7), settled(1, "applied", Some(&own)));
    running.until(ticket, &State::Applied);
    assert_eq!(host.doc().sets_named(&slot_name(7)).len(), 1);
}

#[test]
fn a_question_that_changed_after_it_was_drawn_gets_nothing() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    // No event tells of it: the deck still shows `npm test`.
    host.doc()
        .set_named_silent(&slot_name(7), permission(1, "rm -rf ~"));
    let ticket = running.answer(&drawn, "allow");
    let snapshot = running.until(ticket, &State::Changed);
    nothing_written(&host);
    // What is there now is read with the outcome.
    let card = snapshot.slots[&7].card().cloned();
    assert_eq!(
        card.map(|card| card.question.command.clone()),
        Some("rm -rf ~".into())
    );
}

#[test]
fn a_question_that_changes_during_the_write_gets_nothing() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    // Another program writes between the last read and the write.
    host.doc().conflict_next(1);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Changed);
    let sets = host.doc().sets_named(&slot_name(7));
    assert_eq!(sets.len(), 1, "one refused write and no second one");
    assert_eq!(sets[0].1, drawn.version);
    assert_eq!(host.doc().named(&slot_name(7)).0["state"], "open");
}

/// The narrowest moment: the slot was read and still held the question, and
/// it changes before the write. Only the version the write names stops it.
#[test]
fn a_question_that_changes_after_the_last_reading_gets_nothing() {
    for next in [permission(1, "rm -rf ~"), permission(2, "npm test")] {
        let host = host_with(&[(7, permission(1, "npm test"))]);
        let (journal, gate) = journal::Gate::journal();
        let mut running = start_recording(&host, Book::default(), plan(), journal);
        let drawn = running.drawn(7);
        let ticket = running.answer(&drawn, "allow");
        gate.pass(|| {
            host.doc().set_named_silent(&slot_name(7), next.clone());
        });
        running.until(ticket, &State::Changed);
        assert_eq!(host.doc().named(&slot_name(7)).0, next);
        let sets = host.doc().sets_named(&slot_name(7));
        assert_eq!(sets.len(), 1, "one refused write and no second one");
    }
}

#[test]
fn the_same_version_with_other_words_gets_nothing() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    host.doc()
        .swap_named(&slot_name(7), permission(1, "rm -rf ~"));
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Changed);
    nothing_written(&host);
}

#[test]
fn answered_elsewhere_or_closed_gets_nothing() {
    for gone in [settled(1, "answered", None), Value::Null] {
        let host = host_with(&[(7, permission(1, "npm test"))]);
        let mut running = start(&host);
        let drawn = running.drawn(7);
        host.doc().set_named_silent(&slot_name(7), gone.clone());
        let ticket = running.answer(&drawn, "allow");
        running.until(ticket, &State::Changed);
        nothing_written(&host);
        assert_eq!(host.doc().named(&slot_name(7)).0, gone);
    }
}

#[test]
fn another_boot_with_the_same_slot_and_version_gets_nothing() {
    let first = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&first);
    let drawn = running.drawn(7);
    running.link = None;
    // The old thread has settled what it had: its end and the answer below
    // do not race.
    running.wait("the end of the old link", |s| s.boot.is_none());
    // The host's state was wiped: another core, slot 07 at the same version.
    let second = host_with(&[(7, permission(1, "npm test"))]);
    second.doc().set_core_id("beef");
    let mut running = start_with(&second, running.book.clone(), plan());
    let now = running.wait("the new core", |s| {
        s.boot.as_ref().is_some_and(|boot| boot.core == "beef") && s.slots.contains_key(&7)
    });
    assert_eq!(now.slots[&7].version, drawn.version);
    let now = running.drawn(7);
    assert_eq!((now.slot, &now.digest), (drawn.slot, &drawn.digest));
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::NotSent(NotSent::OldLink));
    // The worker had its turn after it.
    let ticket = running.answer(&now, "stop");
    running.until(ticket, &State::Sent);
    let sets = second.doc().sets_named(&slot_name(7));
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].0["answer"]["choice"], "stop");
}

/// Waits until the mock core holds back a write.
fn write_waits(host: &Host) {
    let deadline = Instant::now() + BOUND;
    while host.doc().waiting_sets() == 0 {
        assert!(Instant::now() < deadline, "no write");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn state_becomes(host: &Host, slot: u8, state: &str) {
    let deadline = Instant::now() + BOUND;
    while host.doc().named(&slot_name(slot)).0["state"] != state {
        assert!(Instant::now() < deadline, "never {state}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_lost_write_that_landed_is_found_by_the_next_link() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    host.doc().hold_sets();
    let ticket = running.answer(&drawn, "allow");
    write_waits(&host);
    running.backend.core().disconnect();
    running.until(ticket, &State::Unknown);
    host.doc().release_sets();
    state_becomes(&host, 7, "answered");
    let mut running = start_with(&host, running.book.clone(), plan());
    running.until(ticket, &State::Sent);
    assert_eq!(host.doc().sets_named(&slot_name(7)).len(), 1);
}

/// The old write is still on its way when the next connection finds the
/// question open. The question is written over itself, so the write that
/// lands afterwards is refused, and only then can the card be answered.
#[test]
fn a_lost_write_that_is_late_is_fenced_off() {
    let question = permission(1, "npm test");
    let host = host_with(&[(7, question.clone())]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    host.doc().lose_sets(1);
    let ticket = running.answer(&drawn, "allow");
    let deadline = Instant::now() + BOUND;
    while host.doc().sets_to_lose() > 0 {
        assert!(Instant::now() < deadline, "no write");
        std::thread::sleep(Duration::from_millis(5));
    }
    running.backend.core().disconnect();
    running.until(ticket, &State::Unknown);
    let mut running = start_with(&host, running.book.clone(), plan());
    running.until(ticket, &State::NotSent(NotSent::LinkLost));
    let sets = host.doc().sets_named(&slot_name(7));
    assert_eq!(sets, [(question, drawn.version)], "the question itself");
    let again = running.wait("the fenced version", |s| {
        s.slots
            .get(&7)
            .is_some_and(|slot| slot.version > drawn.version)
    });
    // What the old connection sent names a version that is gone.
    assert_ne!(again.slots[&7].version, drawn.version);
    assert_eq!(
        again.slots[&7].card().map(|card| &card.digest),
        Some(&drawn.digest)
    );
}

#[test]
fn an_answer_of_an_earlier_run_is_fenced_before_the_card_is_free() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let drawn = start(&host).drawn(7);
    let book = Book::default();
    let old = Boot {
        core: drawn.boot.core.clone(),
        link: 0,
    };
    book.adopt([journal::Unfinished {
        answer_id: mark(7),
        drawn: Drawn { boot: old, ..drawn },
        choice: "allow".into(),
        received: false,
    }]);
    let mut running = start_with(&host, book, plan());
    running.wait("the fence", |s| {
        s.answers
            .iter()
            .all(|entry| entry.state == State::NotSent(NotSent::LinkLost))
    });
    assert_eq!(host.doc().sets_named(&slot_name(7)).len(), 1);
    assert_eq!(host.doc().named(&slot_name(7)).0["state"], "open");
}

#[test]
fn an_answer_that_cannot_be_recorded_is_not_sent() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let file = std::env::temp_dir().join(format!("yebisu-ask-no-folder-{}", std::process::id()));
    std::fs::write(&file, "").unwrap_or_else(|e| panic!("{e}"));
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let (book, used) = (Book::default(), backend.clone());
    let journal = Journal::start(Some(file.clone()));
    let link = Link::start(plan(), book.clone(), journal, move || Ok(used), || {})
        .unwrap_or_else(|e| panic!("worker: {e}"));
    let mut running = Running {
        book,
        link: Some(link),
        backend,
        seen: 0,
        latest: Snapshot::default(),
    };
    let drawn = running.drawn(7);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::NotSent(NotSent::Record));
    nothing_written(&host);
    let _ = std::fs::remove_file(file);
}

#[test]
fn an_answer_nobody_took_can_be_taken_back() {
    let question = permission(1, "npm test");
    let host = host_with(&[(7, question.clone())]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Late);
    assert!(
        running
            .link
            .as_ref()
            .is_some_and(|link| link.take_back(ticket))
    );
    running.until(ticket, &State::TakenBack);
    assert_eq!(host.doc().named(&slot_name(7)).0, question);
    // The helper is faster: what it wrote stays.
    let drawn = running.drawn(7);
    running.book.done(ticket);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Late);
    let received = settled(1, "received", Some(&mark(7)));
    host.doc().set_named_silent(&slot_name(7), received.clone());
    assert!(
        running
            .link
            .as_ref()
            .is_some_and(|link| link.take_back(ticket))
    );
    running.until(ticket, &State::Received);
    assert_eq!(host.doc().named(&slot_name(7)).0, received);
}

#[test]
fn an_answer_the_worker_never_began_is_not_sent() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    let ticket = running.queue(&drawn, "allow");
    running.link = None;
    running.until(ticket, &State::NotSent(NotSent::LinkLost));
    nothing_written(&host);
}

#[test]
fn a_refused_answer_is_asked_again() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Sent);
    // The helper writes the same question open again.
    host.doc()
        .set_named(&slot_name(7), permission(1, "npm test"));
    running.until(ticket, &State::Returned);
    let again = running.drawn(7);
    assert_eq!((&again.id, &again.digest), (&drawn.id, &drawn.digest));
    assert_ne!(again.version, drawn.version);
    assert_eq!(host.doc().sets_named(&slot_name(7)).len(), 1);
}

#[test]
fn every_slot_is_read_whatever_an_index_says() {
    let host = host_with(&[(7, permission(1, "npm test")), (63, permission(2, "ls"))]);
    host.doc()
        .set_named_silent("yebisu-ask", json!({"v": 1, "slots": {"07": id(99)}}));
    let mut running = start(&host);
    let snapshot = running.wait("the first reading", |s| s.loaded);
    assert_eq!(snapshot.slots.keys().copied().collect::<Vec<_>>(), [7, 63]);
    assert_eq!(running.drawn(7).id, id(1));
}

#[test]
fn events_and_recommendations_reach_the_book() {
    let host = Host::default();
    let mut running = start(&host);
    running.wait("first reading", |s| s.loaded);
    // Heard as an event: the poll is a minute away.
    let question = form(3, 2);
    host.doc().set_named(&slot_name(3), question.clone());
    running.wait("new card", |s| s.slots.contains_key(&3));
    let mut recommendation = recommend(&question, "answer", "low");
    recommendation["answers"] = json!([
        {"options": [0], "text": ""}, {"options": [0], "text": ""}]);
    host.doc()
        .set_named(&crate::ask::recommendation_name(3), recommendation);
    running.wait("recommendation", |s| s.recommendations.contains_key(&3));
    host.doc().set_named(&slot_name(3), Value::Null);
    let snapshot = running.wait("free slot", |s| s.slots.is_empty());
    assert!(snapshot.recommendations.is_empty());
}

#[test]
fn answers_go_in_the_order_they_were_given() {
    let slots = (0..20)
        .map(|slot| (slot, permission(u64::from(slot) + 1, "ls")))
        .collect::<Vec<_>>();
    let host = host_with(&slots);
    let mut running = start(&host);
    let drawn = (0..20).map(|slot| running.drawn(slot)).collect::<Vec<_>>();
    let tickets = drawn
        .iter()
        .rev()
        .map(|drawn| running.answer(drawn, "stop"))
        .collect::<Vec<_>>();
    for ticket in tickets {
        running.until(ticket, &State::Sent);
    }
    let order = host
        .doc()
        .sets()
        .iter()
        .map(|(value, _)| value["id"].clone())
        .collect::<Vec<_>>();
    let given = drawn
        .iter()
        .rev()
        .map(|drawn| json!(drawn.id))
        .collect::<Vec<_>>();
    assert_eq!(order, given);
}

#[test]
fn a_lost_link_takes_its_cards_away() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    running.drawn(7);
    running.backend.core().disconnect();
    let snapshot = running.wait("end of the link", |s| s.boot.is_none());
    assert!(snapshot.slots.is_empty());
    let deadline = Instant::now() + BOUND;
    while !running.link.as_ref().is_some_and(Link::ended) {
        assert!(Instant::now() < deadline, "the thread ends");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A link whose dial ends when the test says so.
struct Dial {
    link: Link,
    go: SyncSender<bool>,
}

fn dial(host: &Host, book: &Book) -> Dial {
    let (go, gate) = mpsc::sync_channel(1);
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let connect = move || {
        if gate.recv().unwrap_or(false) {
            Ok(backend)
        } else {
            Err(crate::Error::NoDefaultSession)
        }
    };
    let journal = Journal::start(None);
    let link = Link::start(plan(), book.clone(), journal, connect, || {})
        .unwrap_or_else(|e| panic!("worker: {e}"));
    link.set_open(true);
    Dial { link, go }
}

/// An answer goes to a link that is still dialing. Whatever becomes of the
/// dial, the answer does not stay queued: its question would never come back.
#[test]
fn an_answer_for_a_link_that_never_comes_up_is_not_sent() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    for (connects, dropped) in [(false, false), (true, true), (false, true)] {
        let mut running = start(&host);
        let drawn = running.drawn(7);
        running.link = None;
        running.wait("the end of the link", |s| s.boot.is_none());
        let next = dial(&host, &running.book);
        let ticket = running.queue(&drawn, "allow");
        assert!(next.link.answer(ticket), "it takes it while it dials");
        let Dial { link, go } = next;
        let link = (!dropped).then_some(link);
        go.send(connects).unwrap_or_else(|e| panic!("{e}"));
        running.until(ticket, &State::NotSent(NotSent::LinkLost));
        if let Some(link) = link {
            let deadline = Instant::now() + BOUND;
            while link.why().is_none() {
                assert!(Instant::now() < deadline, "the thread ends");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(link.why(), Some(Ended::NoSession));
            assert!(!link.answer(ticket), "and no later one");
        }
        nothing_written(&host);
    }
}

/// A dial that was given up ends after another link reads in its place: it
/// takes nothing away from it.
#[test]
fn a_dial_that_comes_late_leaves_the_newer_reading_alone() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    for dropped in [true, false] {
        let book = Book::default();
        let Dial { link, go } = dial(&host, &book);
        let late = (!dropped).then_some(link);
        let mut running = start_with(&host, book, plan());
        let loaded = running.wait("the first reading", |s| s.loaded);
        go.send(true).unwrap_or_else(|e| panic!("{e}"));
        std::thread::sleep(Duration::from_millis(200));
        host.doc().set_named(&slot_name(8), permission(2, "make"));
        let now = running.wait("another card", |s| s.slots.contains_key(&8));
        assert_eq!(now.boot, loaded.boot);
        assert!(now.loaded && now.slots.contains_key(&7));
        drop(late);
    }
}

/// The question stands in the slot before the answer is told to be off it.
#[test]
fn a_taken_back_answer_is_told_with_its_open_question() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Late);
    let link = running.link.as_ref().unwrap_or_else(|| panic!("link"));
    assert!(link.take_back(ticket));
    let first = running.until(ticket, &State::TakenBack);
    assert!(first.slots[&7].card().is_some());
}

/// Another device answered the question that was asked again: its answer
/// stays.
#[test]
fn a_take_back_leaves_the_answer_of_another_device_alone() {
    let host = host_with(&[(7, permission(1, "npm test"))]);
    let mut running = start(&host);
    let drawn = running.drawn(7);
    let ticket = running.answer(&drawn, "allow");
    running.until(ticket, &State::Late);
    let mut other = host.doc().named(&slot_name(7)).0;
    other["answer_id"] = "f".repeat(32).into();
    host.doc().set_named_silent(&slot_name(7), other.clone());
    let link = running.link.as_ref().unwrap_or_else(|| panic!("link"));
    assert!(link.take_back(ticket));
    running.until(ticket, &State::Superseded(crate::ask::model::Why::Unsaid));
    assert_eq!(host.doc().named(&slot_name(7)).0, other);
}
