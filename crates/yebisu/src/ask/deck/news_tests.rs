//! What the owner is told of answers: only what the ledger and the slot
//! prove, and all of it.
use super::*;
use serde_json::json;

fn foreign(number: u64, state: &str, why: Option<&str>) -> Value {
    let mut value = settled(number, state, Some(&"f".repeat(32)));
    if let Some(why) = why {
        value["why"] = why.into();
    }
    if state == "answered" {
        value["answer"] = json!({"choice": "allow"});
        value["shown_digest"] = "a".repeat(64).into();
    }
    value
}

fn notes(table: &Table) -> Vec<Note> {
    table.deck.record().notes().to_vec()
}

fn steps(table: &mut Table, count: usize) {
    for _ in 0..count {
        table.step();
    }
}

/// Another device said Yes, the terminal had already said No.
#[test]
fn a_superseded_answer_of_another_device_is_not_the_decision() {
    let mut table = three();
    table
        .reading
        .slot(5, &foreign(1, "superseded", Some("terminal")), 3);
    table.step();
    let told = table.deck.record().elsewhere().to_vec();
    assert!(
        told.iter().all(|e| e.choice != "allow"),
        "told as decided with Yes"
    );
}

/// The same, seen in two readings.
#[test]
fn what_another_device_answered_is_told_again_when_it_had_no_effect() {
    let mut table = three();
    table.reading.slot(5, &foreign(1, "answered", None), 2);
    table.step();
    table
        .reading
        .slot(5, &foreign(1, "superseded", Some("terminal")), 3);
    table.step();
    let told = table.deck.record().elsewhere().to_vec();
    assert!(told.iter().all(|e| e.choice != "allow"));
}

/// Another device answered and took it back; then this one answers.
#[test]
fn an_answer_another_device_took_back_decided_nothing() {
    let mut table = three();
    table.reading.slot(5, &foreign(1, "answered", None), 2);
    table.step();
    table.reading.slot(5, &permission(1, "npm test"), 3);
    steps(&mut table, 2);
    let ticket = table.written("stop");
    let own = table.reading.answer_id(ticket);
    table.reading.slot(5, &settled(1, "applied", Some(&own)), 5);
    table.step();
    let told = table.deck.record().elsewhere().to_vec();
    assert!(
        told.is_empty(),
        "decided here, listed as decided without this device"
    );
}

/// Another device wrote an answer that nobody takes. The agent waits.
#[test]
fn an_answer_of_another_device_that_nobody_takes_still_waits() {
    let mut table = three();
    table.deck.blocked(HOST, vec![blocked("t1", 1)], sessions());
    table.step();
    table.reading.slot(5, &foreign(1, "answered", None), 2);
    for _ in 0..600 {
        table.step();
    }
    table.paint();
    table.pass(1000);
    table.deck.next(table.now);
    steps(&mut table, 3);
    assert_eq!(
        table.deck.waiting(),
        3,
        "t1 waits and is nothing on the deck"
    );
}

/// The answer was not sent; the host is away; when it is back the question
/// is gone.
#[test]
fn an_answer_not_sent_to_a_question_that_is_gone_is_told() {
    let mut told = Vec::new();
    for end in [Value::Null, settled(1, "superseded", None)] {
        let mut table = three();
        assert_eq!(table.choose("allow"), Pressed::Answered);
        table.send();
        table.step();
        // The link ends before the worker takes it.
        table.reading.book.close(&table.reading.boot.clone());
        table.step();
        steps(&mut table, 100);
        table.reading = crate::ask::test_support::Reading::again(table.reading.book.clone(), 2);
        table.reading.slot(2, &permission(3, "make"), 1);
        table.reading.slot(9, &permission(2, "git status"), 1);
        if !end.is_null() {
            table.reading.slot(5, &end, 4);
        }
        steps(&mut table, 3);
        told.push(notes(&table).len());
    }
    assert_eq!(told, [1, 1], "nobody says that the Yes was not sent");
}

/// The helper gave the answer back, and the agent died before the card was
/// looked at.
#[test]
fn a_returned_answer_whose_question_goes_is_told() {
    let mut table = three();
    table.written("allow");
    table.reading.slot(5, &permission(1, "npm test"), 3);
    table.step();
    table.reading.slot(5, &Value::Null, 4);
    steps(&mut table, 2);
    assert_eq!(notes(&table).len(), 1);
}

/// The host was rebooted: no answer of the night had an effect.
#[test]
fn every_answer_without_effect_is_told() {
    let slots = (1..=24)
        .map(|n| (n as u8, permission(n, &format!("cmd {n}"))))
        .collect::<Vec<_>>();
    let mut table = Table::new(&slots);
    let mut own = Vec::new();
    for _ in 0..24 {
        let number = table.current().unwrap_or_else(|| panic!("no card"));
        let ticket = table.written("allow");
        own.push((number, table.reading.answer_id(ticket)));
        table.step();
    }
    for (number, own) in &own {
        let mut gone = settled(*number, "superseded", Some(own));
        gone["why"] = "gone".into();
        table.reading.slot(*number as u8, &gone, 9);
    }
    table.step();
    let told = notes(&table);
    assert_eq!(told.len(), 24);
}

/// A notice was put away; the terminal now asks for something else.
#[test]
fn another_wait_of_a_dismissed_terminal_is_a_notice() {
    let mut table = Table::new(&[]);
    let mut first = blocked("t9", 9);
    first.message = "Sign in".into();
    table.deck.blocked(HOST, vec![first], sessions());
    steps(&mut table, 4);
    assert_eq!(table.deck.waiting(), 1);
    table.deck.next(table.now);
    table.paint();
    table.pass(1000);
    table.deck.dismiss(table.now);
    let mut second = blocked("t9", 9);
    second.kind = Kind::Permission;
    second.message = "Run rm -rf build".into();
    table.deck.blocked(HOST, vec![second], sessions());
    for _ in 0..600 {
        table.step();
    }
    assert_eq!(table.deck.waiting(), 1);
}

/// The same for a session in tmux: its record names another wait.
#[test]
fn another_wait_of_a_dismissed_session_is_a_notice() {
    let mut table = Table::new(&[]);
    let agents = |since| {
        let mut waits = record("tmux", "");
        waits.since = since;
        Some(Arc::new(HostAgents {
            waiting: vec![waits],
            ..Default::default()
        }))
    };
    table.deck.agents(HOST, agents(1_000));
    steps(&mut table, 14);
    assert_eq!(table.deck.waiting(), 1);
    table.deck.next(table.now);
    table.paint();
    table.pass(1000);
    table.deck.dismiss(table.now);
    table.step();
    // The next discovery, 10 s later: answered in tmux, and it asks again.
    table.deck.agents(HOST, agents(9_000));
    for _ in 0..3600 {
        table.step();
    }
    assert_eq!(table.deck.waiting(), 1);
}

/// A slot that could not be shown was put away; later another question that
/// cannot be shown is there.
#[test]
fn another_unreadable_question_in_a_slot_is_a_card() {
    let broken = |n: u64| with_question(&permission(n, "x"), |q| q["kind"] = "other".into());
    let mut table = Table::new(&[(4, broken(1))]);
    assert_eq!(table.deck.waiting(), 1);
    table.deck.dismiss(table.now);
    table.step();
    assert_eq!(table.deck.waiting(), 0);
    table.reading.slot(4, &settled(1, "superseded", None), 2);
    steps(&mut table, 3);
    table.reading.slot(4, &broken(2), 3);
    steps(&mut table, 3);
    assert_eq!(table.deck.waiting(), 1);
}

/// Two Codex terminals of one name and folder; one is outside the daemon.
#[test]
fn one_codex_card_stands_for_one_terminal() {
    let card = crate::ask::test_support::with_card(&permission(1, "make"), |card| {
        card["agent"] = "codex".into();
        card["terminal"] = Value::Null;
        card["session_name"] = "Fix the tests".into();
    });
    let mut table = Table::new(&[(5, card)]);
    let codex = |terminal, pid| {
        let mut one = blocked(terminal, pid);
        one.app = "codex".into();
        one.title = "Fix the tests".into();
        one.folder = "/w/app".into();
        one
    };
    table
        .deck
        .blocked(HOST, vec![codex("t1", 1), codex("t2", 2)], sessions());
    for _ in 0..60 {
        table.step();
    }
    // Nobody knows which of them the card is about, so both are named.
    assert_eq!(table.deck.waiting(), 3);
    table.deck.blocked(HOST, vec![codex("t1", 1)], sessions());
    table.step();
    assert_eq!(table.deck.waiting(), 1);
}

/// An answer of the visit before comes back in this one.
#[test]
fn the_count_of_this_visit_is_of_this_visit() {
    let mut table = three();
    table.written("allow");
    table.deck.close(table.now);
    table.deck.open();
    table.paint();
    table.pass(1000);
    table.written("allow");
    table.reading.slot(5, &permission(1, "npm test"), 3);
    table.step();
    assert_eq!(table.deck.tally().answered, 1);
}

/// The receipt was overwritten while the host was away.
#[test]
fn an_answer_whose_end_was_not_seen_is_not_without_effect() {
    let mut table = Table::new(&[(5, permission(1, "npm test"))]);
    table.written("allow");
    table.reconnect(2);
    table.reading.slot(5, &settled(77, "applied", None), 9);
    table.step();
    assert_eq!(
        table.deck.tally().problems,
        0,
        "the end counts it as `without effect`"
    );
}

/// A new run knows the answer but not the question.
#[test]
fn an_answer_of_an_earlier_run_is_not_called_unseen_here() {
    use crate::ask::journal::Unfinished;
    let mut table = Table::new(&[]);
    let book = table.reading.book.clone();
    let drawn = Drawn {
        host: HOST.into(),
        boot: crate::ask::ledger::Boot {
            core: "c0ffee".into(),
            link: 0,
        },
        slot: 5,
        version: 1,
        id: crate::ask::test_support::id(1),
        digest: "a".repeat(64),
    };
    book.adopt([Unfinished {
        answer_id: "e".repeat(32),
        drawn,
        choice: "plan-edits".into(),
        received: true,
    }]);
    table
        .reading
        .slot(5, &settled(1, "superseded", Some(&"e".repeat(32))), 3);
    table.step();
    let told = notes(&table);
    assert_eq!(told.len(), 1);
    // Neither a question nor the choice's own key: only where it was given.
    let note = &told[0];
    assert_eq!((note.title.as_str(), note.choice.as_str()), ("", ""));
    assert_eq!(note.host, HOST);
}

/// Nobody took it, and the owner put the card away: it is still followed.
#[test]
fn a_dismissed_unconfirmed_answer_is_told_at_its_end() {
    let mut table = three();
    let ticket = table.written("allow");
    let own = table.reading.answer_id(ticket);
    table
        .reading
        .book
        .tick(Instant::now() + Duration::from_secs(60));
    table.step();
    table.deck.step(true, table.now);
    table.paint();
    table.pass(1000);
    table.deck.dismiss(table.now);
    table.step();
    let mut gone = settled(1, "superseded", Some(&own));
    gone["why"] = "gone".into();
    table.reading.slot(5, &gone, 3);
    table.step();
    assert_eq!(notes(&table).len(), 1);
}

/// A take-back asked for that failed, then the helper asks again.
#[test]
fn two_devices_answer_at_once() {
    let mut table = three();
    assert_eq!(table.choose("allow"), Pressed::Answered);
    let ticket = table.send()[0];
    table.step();
    table.reading.slot(5, &foreign(1, "answered", None), 2);
    table.reading.write(ticket, Wrote::Conflict);
    steps(&mut table, 2);
    assert_eq!(
        (notes(&table).len(), notes(&table)[0].ending),
        (1, Ending::Gone)
    );
}

/// The helper claimed the answer, could not give it to the agent and asks
/// again (host/yebisu_ask/deck.py, `reopen`).
#[test]
fn an_answer_that_came_back_is_not_delivered() {
    let mut table = Table::new(&[(5, permission(1, "npm test"))]);
    let ticket = table.written("allow");
    let own = table.reading.answer_id(ticket);
    table
        .reading
        .slot(5, &settled(1, "received", Some(&own)), 3);
    table.step();
    table.reading.slot(5, &permission(1, "npm test"), 4);
    table.step();
    assert_eq!(table.deck.tally().delivered, 0);
}

fn no_effect(why: &str, own: Option<&str>) -> Value {
    let mut value = settled(1, "superseded", own);
    value["why"] = why.into();
    value
}

/// Nothing was sent, and the question goes before its card is seen again.
/// One note, whichever way the answer failed.
#[test]
fn an_answer_that_failed_is_told_when_its_card_cannot_be() {
    type Fail = fn(&mut Table);
    let ways: [(&str, Fail); 4] = [
        ("changed while it was held", |table| {
            table
                .reading
                .slot(5, &permission(1, "npm test -- --all"), 2);
            table.step();
        }),
        ("the write met other words", |table| {
            let ticket = table.send()[0];
            table.step();
            table
                .reading
                .slot(5, &permission(1, "npm test -- --all"), 2);
            table.reading.write(ticket, Wrote::Conflict);
            table.step();
        }),
        ("the write met the same words again", |table| {
            let ticket = table.send()[0];
            table.step();
            table.reading.slot(5, &permission(1, "npm test"), 2);
            table.reading.write(ticket, Wrote::Conflict);
            table.step();
        }),
        ("the app left the screen", |table| table.deck.drop_held()),
    ];
    for (way, fail) in ways {
        for end in [Value::Null, settled(1, "superseded", None)] {
            let mut table = three();
            assert_eq!(table.choose("allow"), Pressed::Answered);
            fail(&mut table);
            table.step();
            assert_eq!(notes(&table), [], "{way}: its card tells");
            table.reading.slot(5, &end, 9);
            steps(&mut table, 3);
            let told = notes(&table);
            assert_eq!(told.len(), 1, "{way}");
            assert_eq!(
                (told[0].ending, told[0].title.as_str()),
                (Ending::Gone, "npm test")
            );
        }
    }
    // Once its card was on the screen that said it, and nothing else does.
    let mut table = Table::new(&[(5, permission(1, "npm test"))]);
    table.choose("allow");
    table.deck.drop_held();
    table.step();
    table.deck.next(table.now);
    table.step();
    assert_eq!(flag(&table), Some(Flag::NotSent(NotSent::Left)));
    table.reading.slot(5, &Value::Null, 9);
    steps(&mut table, 2);
    assert_eq!(notes(&table), []);
}

/// While the host is away no card can tell of the answers that did not go
/// out: they are counted.
#[test]
fn answers_that_did_not_go_out_are_counted_while_their_host_is_away() {
    let mut table = three();
    table.choose("allow");
    table.send();
    table.step();
    table.lose();
    table.step();
    assert_eq!(
        (table.deck.unsent(HOST), table.deck.tally().answered),
        (1, 0)
    );
    table.reconnect(2);
    table.reading.slot(5, &permission(1, "npm test"), 1);
    table.step();
    assert_eq!(table.deck.unsent(HOST), 0, "its card tells");
}

/// An answer of an earlier run, whose host goes again before its slot was
/// read: nothing of it is being sent.
#[test]
fn an_answer_of_an_earlier_run_is_not_on_its_way() {
    let slot = permission(1, "npm test");
    let unfinished = crate::ask::journal::Unfinished {
        answer_id: "e".repeat(32),
        drawn: Drawn {
            host: HOST.into(),
            boot: crate::ask::ledger::Boot {
                core: "c0ffee".into(),
                link: 0,
            },
            slot: 5,
            version: 1,
            id: crate::ask::test_support::id(1),
            digest: crate::ask::test_support::digest_of(&slot),
        },
        choice: "allow".into(),
        received: false,
    };
    let mut table = Table::closed(&[]);
    table.reading.book.adopt([unfinished]);
    table.lose();
    steps(&mut table, 3);
    assert_eq!((table.deck.earlier(HOST), table.deck.on_the_way()), (1, 0));
    // It was made void, and its question went before the card was seen.
    table.reconnect(2);
    table.reading.slot(5, &slot, 3);
    let fence = table.reading.book.to_fence(&table.reading.boot);
    table.reading.book.fenced(fence[0].0);
    table.sync();
    table.reading.slot(5, &Value::Null, 5);
    table.sync();
    assert_eq!(notes(&table).len(), 1);
}

/// What a card says that is no longer there is what its slot proves.
#[test]
fn a_card_that_ended_says_how() {
    let mut released = foreign(1, "applied", None);
    released["choice"] = "release".into();
    for (end, void) in [
        (no_effect("gone", None), Void::Gone),
        (settled(1, "superseded", None), Void::Gone),
        (no_effect("terminal", None), Void::Elsewhere),
        (foreign(1, "answered", None), Void::Elsewhere),
        (foreign(1, "applied", None), Void::Elsewhere),
        (released, Void::Released),
    ] {
        let mut table = three();
        table.reading.slot(5, &end, 2);
        table.step();
        assert_eq!(standing(&table), Some(Standing::Void(void)), "{end}");
        let listed = table.deck.record().elsewhere().len();
        let decided = void == Void::Elsewhere && end["state"] != "answered";
        assert_eq!(listed, usize::from(decided), "{end}");
    }
}

/// The owner put the card of his unconfirmed answer away, and the terminal
/// goes on waiting: it is a notice again, and the answer is counted.
#[test]
fn a_terminal_waits_on_behind_an_answer_that_was_put_away() {
    let mut table = Table::new(&[(5, permission(1, "npm test"))]);
    table.deck.blocked(HOST, vec![blocked("t1", 1)], sessions());
    table.step();
    let ticket = table.written("allow");
    let mut own = foreign(1, "answered", None);
    own["answer_id"] = table.reading.answer_id(ticket).into();
    table.reading.slot(5, &own, 2);
    table
        .reading
        .book
        .tick(Instant::now() + Duration::from_secs(60));
    steps(&mut table, 3);
    assert_eq!(table.deck.waiting(), 1, "its own card stands for it");
    table.deck.next(table.now);
    table.look();
    table.deck.dismiss(table.now);
    steps(&mut table, 4);
    assert_eq!((table.deck.waiting(), table.deck.put_away(HOST)), (1, 1));
}
