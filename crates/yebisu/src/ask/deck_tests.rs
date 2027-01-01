//! The card on the screen: what may change it, what an answer does, and what
//! comes back.
use super::{press::*, *};
use crate::ask::{
    ledger::Wrote,
    model::Why,
    notice::{Kind, Place},
    test_support::{form, permission, recommend, settled, with_question},
    test_table::{HOST, NOW_MS, Table},
};
use serde_json::Value;

#[path = "deck/lost_tests.rs"]
mod lost_tests;
#[path = "deck/news_tests.rs"]
mod news_tests;

fn three() -> Table {
    Table::new(&[
        (2, permission(3, "make")),
        (5, permission(1, "npm test")),
        (9, permission(2, "git status")),
    ])
}

fn standing(table: &Table) -> Option<Standing> {
    table.deck.front().map(|front| front.standing)
}

fn flag(table: &Table) -> Option<Flag> {
    table.deck.current()?.flag.clone()
}

#[test]
fn an_answer_brings_the_next_card_and_waits_to_be_undone() {
    let mut table = three();
    assert_eq!((table.current(), table.deck.position()), (Some(1), (1, 3)));
    assert_eq!(table.choose("allow"), Pressed::Answered);
    assert_eq!((table.current(), table.deck.position()), (Some(2), (2, 3)));
    assert_eq!(table.deck.last_held(), Some(("Yes", "app")));
    table.sync();
    assert_eq!(table.ids(), [2, 3], "held, it is no card");
    let early = table.now + HOLD - Duration::from_millis(1);
    assert!(table.deck.due(early).is_empty());
    let due = table.deck.due(table.now + HOLD);
    assert_eq!(due.len(), 1);
    assert!(table.deck.release_held().is_empty(), "handed out once");
}

#[test]
fn undo_brings_the_card_back_to_the_front() {
    let mut table = three();
    table.choose("allow");
    table.paint();
    table.pass(500);
    table.choose("stop");
    assert!(table.deck.undo());
    assert_eq!((table.current(), table.deck.held()), (Some(2), 1));
    assert!(table.deck.undo());
    assert!(!table.deck.undo());
    assert_eq!(table.current(), Some(1));
    table.sync();
    assert_eq!(table.ids(), [1, 2, 3]);
    assert_eq!(table.deck.position(), (1, 3));
    // It is a card like any other: not at once.
    let soon = Pressed::Ignored(Ignored::TooSoon);
    assert_eq!(table.choose("allow"), soon);
}

#[test]
fn a_change_while_an_answer_is_held_drops_it() {
    let mut table = three();
    table.choose("allow");
    table.reading.slot(5, &permission(1, "rm -rf ~"), 2);
    table.step();
    assert_eq!(table.deck.held(), 0, "nothing is left to send");
    // The new words are a card of their own, right after this one.
    assert_eq!(table.ids(), [2, 1, 3]);
    table.deck.step(true, table.now);
    table.step();
    let changed = Flag::Changed {
        parts: vec![Part::Command],
        answered: true,
    };
    assert_eq!(flag(&table), Some(changed));
    // Decided elsewhere: no card, a line.
    table.choose("stop");
    table.reading.slot(5, &settled(1, "superseded", None), 3);
    table.step();
    let notes = table.deck.record().notes();
    assert_eq!((notes.len(), notes[0].ending), (1, Ending::Gone));
    assert_eq!(notes[0].choice, "No");
}

#[test]
fn the_same_words_at_another_version_keep_a_held_answer() {
    let mut table = three();
    table.choose("allow");
    table.reading.slot(5, &permission(1, "npm test"), 2);
    table.sync();
    let held = table.deck.release_held();
    assert_eq!((held.len(), held[0].drawn.version), (1, 2));
}

#[test]
fn a_change_takes_the_buttons_and_never_the_words() {
    let mut table = three();
    let down = table.deck.down(Press::Choice("allow".into()), table.now);
    let down = down.unwrap_or_else(|e| panic!("{e:?}"));
    table.reading.slot(5, &permission(1, "rm -rf ~"), 2);
    table.sync();
    assert_eq!(standing(&table), Some(Standing::Void(Void::Changed)));
    let command = table.deck.current().and_then(Item::card);
    let command = command.map(|card| card.question.command.clone());
    assert_eq!(command.as_deref(), Some("npm test"));
    table.pass(1000);
    let up = table.deck.up(&down, table.now);
    assert_eq!(up, Pressed::Ignored(Ignored::Stale));
    assert_eq!(table.choose("allow"), Pressed::Ignored(Ignored::NotLive));
    // A press meant for a choice does not land on Next.
    table.deck.next(table.now);
    assert_eq!(standing(&table), Some(Standing::Void(Void::Changed)));
    table.paint();
    table.pass(400);
    table.deck.next(table.now);
    table.step();
    assert_eq!(
        (table.current(), standing(&table)),
        (Some(1), Some(Standing::Live))
    );
    let changed = Flag::Changed {
        parts: vec![Part::Command],
        answered: false,
    };
    assert_eq!(flag(&table), Some(changed));
}

#[test]
fn a_question_decided_elsewhere_stays_until_next() {
    let ends = [
        (
            settled(1, "received", Some(&"f".repeat(32))),
            Void::Elsewhere,
        ),
        (Value::Null, Void::Gone),
        (permission(8, "ls"), Void::Gone),
    ];
    for (end, void) in ends {
        let mut table = three();
        table.reading.slot(5, &end, 2);
        table.step();
        assert_eq!(standing(&table), Some(Standing::Void(void)), "{end}");
        assert_eq!(table.current(), Some(1));
        table.deck.next(table.now);
        assert_eq!(table.current(), Some(2));
    }
}

#[test]
fn the_same_words_again_are_the_same_card() {
    let mut table = three();
    let down = table.deck.down(Press::Choice("allow".into()), table.now);
    let down = down.unwrap_or_else(|e| panic!("{e:?}"));
    table.reading.slot(5, &permission(1, "npm test"), 2);
    table.sync();
    assert_eq!(
        (table.current(), standing(&table)),
        (Some(1), Some(Standing::Live))
    );
    // The version it went down on is gone, and the first moment is new.
    table.pass(1000);
    let stale = Pressed::Ignored(Ignored::Stale);
    assert_eq!(table.deck.up(&down, table.now), stale);
    assert_eq!(table.choose("allow"), Pressed::Ignored(Ignored::TooSoon));
    table.paint();
    table.pass(400);
    assert_eq!(table.choose("allow"), Pressed::Answered);
    assert_eq!(table.deck.release_held()[0].drawn.version, 2);
}

#[test]
fn a_lost_connection_keeps_the_card_and_its_place() {
    let mut table = three();
    table.reading.book.close(&table.reading.boot);
    table.step();
    assert_eq!(
        (table.current(), standing(&table)),
        (Some(1), Some(Standing::Checking))
    );
    assert_eq!(table.choose("allow"), Pressed::Ignored(Ignored::NotLive));
    table.reconnect(2);
    for (slot, value) in [
        (9, permission(2, "git status")),
        (5, permission(1, "npm test")),
    ] {
        table.reading.slot(slot, &value, 7);
    }
    table.step();
    assert_eq!(
        (table.current(), standing(&table)),
        (Some(1), Some(Standing::Live))
    );
    assert_eq!(table.ids(), [1, 2], "the third is gone");
    assert_eq!(table.choose("allow"), Pressed::Answered);
    let answer = table.deck.release_held().remove(0);
    assert_eq!((answer.drawn.boot.link, answer.drawn.version), (2, 7));
}

#[test]
fn an_answer_is_followed_and_counted_once() {
    let mut table = three();
    let ticket = table.written("allow");
    assert_eq!((table.ids(), table.deck.on_the_way()), (vec![2, 3], 1));
    let own = table.reading.answer_id(ticket);
    let received = settled(1, "received", Some(&own));
    table.reading.slot(5, &received, 3);
    assert_eq!(table.step().len(), 1);
    assert_eq!(table.step().len(), 0, "told once");
    table.reading.slot(5, &settled(1, "applied", Some(&own)), 4);
    assert_eq!(table.step().len(), 1);
    let tally = Tally {
        answered: 1,
        delivered: 1,
        ..Tally::default()
    };
    assert_eq!(table.deck.tally(), tally);
    assert!(table.deck.record().elsewhere().is_empty(), "it was ours");
}

#[test]
fn an_answer_without_effect_is_told() {
    let mut table = three();
    let ticket = table.written("stop");
    let own = table.reading.answer_id(ticket);
    let mut superseded = settled(1, "superseded", Some(&own));
    superseded["why"] = "terminal".into();
    table.reading.slot(5, &superseded, 3);
    table.step();
    let want = Note {
        ending: Ending::Superseded(Why::Terminal),
        host: HOST.into(),
        answer_id: Some(own.clone()),
        title: "npm test".into(),
        choice: "No".into(),
    };
    assert_eq!(table.deck.record().notes(), [want]);
    let note = table.deck.record().notes()[0].clone();
    table.deck.record_mut().note_read(&note);
    assert!(table.deck.record().notes().is_empty());
}

#[test]
fn what_was_not_sent_comes_back_after_the_card_on_the_screen() {
    let mut table = three();
    assert_eq!(table.choose("allow"), Pressed::Answered);
    let ticket = table.send()[0];
    table.step();
    table.reading.book.refuse(ticket, NotSent::Busy);
    table.step();
    assert_eq!((table.current(), table.ids()), (Some(2), vec![2, 1, 3]));
    table.deck.step(true, table.now);
    assert_eq!(flag(&table), Some(Flag::NotSent(NotSent::Busy)));
    assert_eq!(table.deck.tally().answered, 0);
    // Answered again, the reason is told no more.
    table.step();
    table.written("allow");
    table.reading.slot(5, &permission(1, "npm test"), 4);
    table.step();
    assert_eq!(table.ids(), [2, 3, 1]);
    let back = table.deck.items().find(|item| item.since_ms == 1_001_000);
    assert_eq!(
        back.and_then(|item| item.flag.clone()),
        Some(Flag::Returned)
    );
}

#[test]
fn an_unconfirmed_answer_is_a_card_that_takes_no_answer() {
    let mut table = three();
    table.written("allow");
    table
        .reading
        .book
        .tick(Instant::now() + Duration::from_secs(60));
    table.step();
    table.deck.step(true, table.now);
    let content = table.deck.current().map(|item| item.content.clone());
    let Some(Content::Undelivered {
        choice,
        can_take_back,
        ..
    }) = content
    else {
        panic!("{content:?}");
    };
    assert_eq!((choice.as_str(), can_take_back), ("Yes", true));
    table.paint();
    table.pass(1000);
    assert_eq!(table.choose("allow"), Pressed::Ignored(Ignored::Nothing));
    table.deck.dismiss(table.now);
    table.step();
    assert_eq!(table.ids(), [2, 3]);
    assert_eq!(table.deck.waiting(), 2);
}

/// The card of an unconfirmed answer says what became of it, and never that
/// nothing was sent when it was.
#[test]
fn an_unconfirmed_answer_that_is_settled_says_how() {
    let late = || {
        let mut table = three();
        let ticket = table.written("allow");
        let own = table.reading.answer_id(ticket);
        let later = Instant::now() + Duration::from_secs(60);
        table.reading.book.tick(later);
        table.step();
        table.deck.step(true, table.now);
        table.step();
        let item = table.deck.current().map(|item| item.content.clone());
        assert!(matches!(item, Some(Content::Undelivered { .. })));
        (table, own)
    };
    let (mut table, own) = late();
    let received = settled(1, "received", Some(&own));
    table.reading.slot(5, &received, 3);
    table.step();
    let void = |state| Some(Standing::Void(Void::Answer(state)));
    assert_eq!(standing(&table), void(State::Received));
    let (mut table, own) = late();
    table
        .reading
        .slot(5, &settled(1, "superseded", Some(&own)), 3);
    table.step();
    assert_eq!(standing(&table), void(State::Superseded(Why::Unsaid)));
}

/// The core refused the write: what is there now comes back marked.
#[test]
fn a_refused_write_brings_the_changed_card_back_marked() {
    let conflict = |next: &Value| {
        let mut table = three();
        assert_eq!(table.choose("allow"), Pressed::Answered);
        let ticket = table.send()[0];
        table.step();
        table.reading.slot(5, next, 2);
        table.reading.write(ticket, Wrote::Conflict);
        table.step();
        table
    };
    let mut table = conflict(&permission(1, "rm -rf ~"));
    assert_eq!(table.ids(), [2, 1, 3]);
    table.deck.step(true, table.now);
    let changed = Flag::Changed {
        parts: vec![Part::Command],
        answered: true,
    };
    assert_eq!(flag(&table), Some(changed));
    let table = conflict(&settled(1, "superseded", None));
    assert_eq!(table.ids(), [2, 3]);
    let notes = table.deck.record().notes();
    assert_eq!(notes.first().map(|note| note.ending), Some(Ending::Gone));
}

#[test]
fn a_taken_back_answer_brings_its_card_back_marked() {
    let mut table = three();
    let ticket = table.written("allow");
    let later = Instant::now() + Duration::from_secs(60);
    table.reading.book.tick(later);
    table.step();
    assert!(table.reading.book.begin_take_back(ticket).is_some());
    table.reading.slot(5, &permission(1, "npm test"), 3);
    table.step();
    assert_eq!(table.ids(), [2, 1, 3]);
    table.deck.step(true, table.now);
    assert_eq!(flag(&table), Some(Flag::TakenBack));
}

/// The owner's own ticks come back with the card, not Claude's.
#[test]
fn ticks_stay_with_their_card() {
    let set = form(1, 2);
    let mut made = recommend(&set, "answer", "low");
    made["answers"] =
        serde_json::json!([{"options": [1], "text": ""}, {"options": [0], "text": ""}]);
    let mut table = Table::closed(&[(5, set), (6, permission(2, "ls"))]);
    table.reading.recommend(5, &made);
    table.sync();
    table.deck.open();
    table.paint();
    table.pass(1000);
    table.press(Press::Option { ask: 0, option: 0 });
    let mine = |table: &Table| table.deck.draft().picked(0, 0);
    table.deck.step(true, table.now);
    assert!(!mine(&table));
    table.deck.step(false, table.now);
    assert!(mine(&table), "after Later");
    table.step();
    assert_eq!(table.press(Press::Submit), Pressed::Answered);
    table.step();
    assert!(table.deck.undo());
    assert!(mine(&table), "after Undo");
    assert!(table.deck.draft().picked(1, 0));
}

/// Words stay with the question when it says something else, and go when its
/// answer was taken.
#[test]
fn words_outlive_a_change_of_their_question() {
    let tell = || Target::Choice("tell".into());
    let mut table = three();
    table.write(tell(), "run lint first");
    table
        .reading
        .slot(5, &permission(1, "npm test -- --all"), 2);
    table.step();
    table.deck.next(table.now);
    table.step();
    assert!(table.deck.has_words());
    assert_eq!(table.choose("allow"), Pressed::Ignored(Ignored::TextLeft));
    table.deck.write_for(Some(tell()));
    table.look();
    assert_eq!(table.press(Press::Text), Pressed::Answered);
    let ticket = table.send()[0];
    table.reading.write(ticket, Wrote::Accepted);
    table.step();
    // It can still come back.
    table
        .reading
        .slot(5, &permission(1, "npm test -- --all"), 4);
    table.step();
    table.deck.step(true, table.now);
    assert!(table.deck.has_words());
    // The question goes and comes: nobody but the owner deletes words.
    table.reading.slot(5, &Value::Null, 5);
    table.step();
    table.deck.next(table.now);
    table.step();
    let back = permission(1, "npm test -- --all");
    table.reading.slot(5, &back, 6);
    table.step();
    for _ in 0..3 {
        if table.current() != Some(1) {
            table.deck.step(true, table.now);
        }
    }
    assert_eq!(table.current(), Some(1));
    assert!(table.deck.has_words());
    // The answer that carries them is taken.
    table.deck.write_for(Some(tell()));
    table.look();
    assert_eq!(table.press(Press::Text), Pressed::Answered);
    let ticket = table.send()[0];
    table.reading.write(ticket, Wrote::Accepted);
    let own = table.reading.answer_id(ticket);
    table.reading.slot(5, &settled(1, "applied", Some(&own)), 8);
    table.step();
    table.reading.slot(5, &back, 9);
    table.step();
    for _ in 0..3 {
        if table.current() != Some(1) {
            table.deck.step(true, table.now);
        }
    }
    assert_eq!(table.current(), Some(1));
    assert!(!table.deck.has_words());
}

#[test]
fn a_double_tap_puts_away_only_the_card_it_was_on() {
    let unreadable = |number: u64| {
        let mut value = permission(number, "ls");
        value["v"] = 9.into();
        value
    };
    let mut table = Table::new(&[(5, unreadable(1)), (6, unreadable(2))]);
    table.deck.dismiss(table.now);
    table.deck.dismiss(table.now);
    table.paint();
    table.pass(399);
    table.deck.dismiss(table.now);
    assert_eq!(table.deck.waiting(), 1);
    table.pass(1);
    table.deck.dismiss(table.now);
    assert_eq!(table.deck.waiting(), 0);
}

#[test]
fn the_same_command_elsewhere_says_where() {
    let at = |number: u64, folder: &str| {
        crate::ask::test_support::with_card(&permission(number, "terraform apply"), |card| {
            card["cwd"] = folder.into();
        })
    };
    let slots = [
        (1, at(1, "/w/app")),
        (2, at(2, "/w/app")),
        (3, at(3, "/w/prod")),
    ];
    let mut table = Table::new(&slots);
    assert_eq!(table.deck.same_command_as_before(), None);
    table.choose("stop");
    assert_eq!(table.deck.same_command_as_before(), Some(Same::Everything));
    table.paint();
    table.pass(5000);
    // Long after the answer went out.
    table.send();
    table.choose("stop");
    assert_eq!(table.deck.same_command_as_before(), Some(Same::OtherFolder));
}

#[test]
fn the_end_stays_until_new_questions_are_asked_for() {
    let mut table = Table::new(&[(5, permission(1, "ls"))]);
    table.choose("allow");
    assert!(table.deck.front().is_none());
    table.reading.slot(6, &permission(2, "make"), 1);
    table.step();
    assert!(table.deck.front().is_none());
    assert_eq!(table.choose("allow"), Pressed::Ignored(Ignored::Nothing));
    table.deck.next(table.now);
    assert_eq!((table.current(), table.deck.position()), (Some(2), (2, 2)));
}

#[test]
fn the_first_card_comes_by_itself_when_the_hosts_were_still_read() {
    let mut table = Table::new(&[]);
    assert!(table.deck.front().is_none());
    table.reading.slot(5, &permission(1, "ls"), 1);
    table.step();
    assert_eq!(table.current(), Some(1));
}

#[test]
fn closing_hands_over_what_is_held_and_opens_where_it_was() {
    let mut table = three();
    table.choose("allow");
    assert_eq!(table.deck.close(table.now).len(), 1);
    table.deck.open();
    assert_eq!(table.current(), Some(2));
    assert_eq!(table.deck.tally(), Tally::default());
}

#[test]
fn a_recommendation_only_fills_its_box() {
    let question = permission(1, "ls");
    let mut table = Table::new(&[(5, question.clone())]);
    assert_eq!(table.choose("always"), Pressed::Armed(Caution::Lasting));
    table
        .reading
        .recommend(5, &recommend(&question, "allow", "low"));
    table.sync();
    assert!(
        table.deck.armed(table.now).is_none(),
        "an armed choice is off"
    );
    assert!(
        table
            .deck
            .current()
            .is_some_and(|item| item.recommendation().is_some())
    );
    // For a moment nothing is a press, and Return never means the suggestion
    // on a card where the owner began to confirm something else.
    table.paint();
    assert_eq!(table.press(Press::Suggested), soon());
    table.pass(399);
    assert_eq!(table.choose("allow"), soon());
    table.pass(1);
    let confirms = Pressed::Ignored(Ignored::TwoSteps);
    assert_eq!(table.press(Press::Suggested), confirms);
    assert_eq!(table.choose("allow"), Pressed::Answered);
}

fn soon() -> Pressed {
    Pressed::Ignored(Ignored::TooSoon)
}

#[test]
fn a_recommendation_for_other_words_is_not_shown() {
    let made = recommend(&permission(1, "ls"), "allow", "low");
    let table = Table::new(&[(5, permission(1, "rm -rf ~"))]);
    let mut table = table;
    table.reading.recommend(5, &made);
    table.step();
    assert!(
        table
            .deck
            .current()
            .is_some_and(|item| item.recommendation().is_none())
    );
}

fn blocked(terminal: &str, pid: i32) -> Blocked {
    Blocked {
        place: Place::terminal("default", terminal),
        attach: String::new(),
        folder: String::new(),
        pid: Some(pid),
        app: "claude".into(),
        kind: Kind::Auth,
        message: String::new(),
        title: String::new(),
    }
}

fn sessions() -> BTreeSet<String> {
    ["default".to_owned()].into()
}

/// The terminal of a card waited and does no more. That proves nothing, so
/// the card stays and can be answered, after the others.
#[test]
fn a_card_whose_terminal_stopped_waiting_goes_last_and_says_so() {
    let mut table = three();
    let waits = |terminals: &[&str]| terminals.iter().map(|t| blocked(t, 1)).collect::<Vec<_>>();
    table
        .deck
        .blocked(HOST, waits(&["t1", "t2", "t3"]), sessions());
    table.step();
    // Its session was not read this time: that says nothing.
    table.deck.blocked(HOST, Vec::new(), BTreeSet::new());
    for _ in 0..3 {
        table.step();
    }
    assert_eq!(table.ids(), [1, 2, 3]);
    table
        .deck
        .blocked(HOST, waits(&["t1", "t2", "t3"]), sessions());
    table.step();
    table.deck.blocked(HOST, waits(&["t3"]), sessions());
    for _ in 0..3 {
        table.step();
    }
    // The one on the screen keeps its place.
    assert_eq!((table.current(), table.ids()), (Some(1), vec![1, 3, 2]));
    assert_eq!(flag(&table), Some(Flag::MaybeDecided));
    assert_eq!(table.choose("allow"), Pressed::Answered);
    // It waits again: nothing is said any more.
    table.deck.undo();
    table
        .deck
        .blocked(HOST, waits(&["t1", "t2", "t3"]), sessions());
    table.step();
    assert_eq!(flag(&table), None);
}

fn record(id: &str, terminal: &str) -> crate::core::agents::WaitingAgent {
    crate::core::agents::WaitingAgent {
        id: id.into(),
        session: if terminal.is_empty() { "" } else { "default" }.into(),
        terminal: terminal.into(),
        since: 7,
        ..Default::default()
    }
}

/// A Claude Code session in tmux or in the background is seen only through
/// its own note that it waits.
#[test]
fn a_session_that_notes_that_it_waits_is_a_notice() {
    let mut table = three();
    let agents = HostAgents {
        // `s1` has a card, `t2` is the terminal of one.
        waiting: vec![
            record("s1", ""),
            record("x", "t2"),
            record("bg", ""),
            record("y", "t8"),
        ],
        ..Default::default()
    };
    table.deck.agents(HOST, Some(Arc::new(agents)));
    table.deck.blocked(HOST, vec![blocked("t8", 8)], sessions());
    for _ in 0..4 {
        table.step();
    }
    assert_eq!(table.deck.waiting(), 4, "t8 reports it by itself");
    table.pass(10_000);
    table.step();
    assert_eq!(table.deck.waiting(), 5, "and is one notice");
    let background = table.deck.items().find(|item| item.since_ms == 7);
    let place = background.map(|item| (item.terminal().is_none(), item.key.clone()));
    let session = Place::Session("bg".into());
    let want = (
        true,
        Key::Notice {
            host: HOST.into(),
            place: session,
        },
    );
    assert_eq!(place, Some(want));
    // The host says nothing any more: neither does the deck.
    table.deck.agents(HOST, None);
    table.step();
    assert_eq!(table.deck.waiting(), 4);
}

#[test]
fn a_waiting_terminal_without_an_open_card_is_a_notice() {
    let mut table = three();
    let list = vec![blocked("t1", 1), blocked("t9", 9)];
    table.deck.blocked(HOST, list, sessions());
    table.sync();
    assert_eq!(table.deck.waiting(), 3, "not at once");
    table.pass(2000);
    table.sync();
    // `t1` has the card of question 1.
    assert_eq!(table.deck.waiting(), 4);
    let notice = table.deck.walk().pop();
    assert!(matches!(notice, Some(Key::Notice { place, .. }) if place.address() == Some("t9")));
    // While the answer is on its way the terminal has its card; once the
    // helper took it and the terminal still waits, it is a notice.
    let ticket = table.written("allow");
    let own = table.reading.answer_id(ticket);
    let mut answered = settled(1, "answered", Some(&own));
    answered["answer"] = serde_json::json!({"choice": "allow"});
    table.reading.slot(5, &answered, 2);
    for _ in 0..3 {
        table.step();
    }
    assert_eq!(table.deck.waiting(), 3);
    table
        .reading
        .slot(5, &settled(1, "received", Some(&own)), 3);
    for _ in 0..3 {
        table.step();
    }
    assert_eq!(table.deck.waiting(), 4);
}

/// Codex's daemon names no terminal: title and folder have to match, and
/// only one card.
#[test]
fn a_codex_terminal_counts_as_its_card_only_when_that_is_certain() {
    let codex = |number, name: &str| {
        crate::ask::test_support::with_card(&permission(number, "ls"), |card| {
            card["agent"] = "codex".into();
            card["terminal"] = Value::Null;
            card["session_name"] = name.into();
        })
    };
    let notices = |slots: &[(u8, Value)], title: &str, folder: &str| {
        let mut table = Table::new(slots);
        let mut terminal = blocked("t9", 9);
        terminal.app = "codex".into();
        terminal.title = title.into();
        terminal.folder = folder.into();
        table.deck.blocked(HOST, vec![terminal], sessions());
        for _ in 0..4 {
            table.step();
        }
        table.deck.waiting() - slots.len()
    };
    let one = [(5, codex(1, "Fix the rounding of invoices"))];
    assert_eq!(notices(&one, "Fix the rounding of invo…", "/w/app"), 0);
    assert_eq!(
        notices(&one, "codex: Fix the rounding of invoices", "/w/app"),
        0
    );
    assert_eq!(notices(&one, "Fix the rounding of invoices", "/w/web"), 1);
    assert_eq!(notices(&one, "", "/w/app"), 1);
    let two = [
        one[0].clone(),
        (6, codex(2, "Fix the rounding of invoices")),
    ];
    assert_eq!(notices(&two, "Fix the rounding of invoices", "/w/app"), 1);
}

#[test]
fn a_terminal_is_a_notice_once_when_two_hosts_list_it() {
    let mut table = Table::new(&[]);
    table.deck.blocked(HOST, vec![blocked("t9", 9)], sessions());
    table.deck.blocked(
        "me@relay",
        vec![blocked("box/t9", 9), blocked("box/t9", 8)],
        sessions(),
    );
    table.sync();
    table.pass(2000);
    table.sync();
    assert_eq!(table.deck.waiting(), 2);
}

#[test]
fn what_was_decided_without_this_device_is_listed_once() {
    let mut table = three();
    let mut other = settled(1, "applied", Some(&"f".repeat(32)));
    other["from"] = "someone".into();
    table.reading.slot(5, &other, 2);
    let mut terminal = settled(2, "superseded", None);
    terminal["why"] = "terminal".into();
    table.reading.slot(9, &terminal, 2);
    table.step();
    table.step();
    let found = table.deck.record().elsewhere();
    let lines = found
        .iter()
        .map(|e| (e.title.as_str(), e.from.as_str(), e.at_ms));
    assert_eq!(
        lines.collect::<Vec<_>>(),
        [("npm test", "someone", 5), ("git status", "", 5)]
    );
    assert_eq!(table.deck.tally().elsewhere, 2);
    // An answer of an earlier run is this device's own.
    let mut table = Table::new(&[]);
    table.deck.record_mut().earlier(["f".repeat(32)], []);
    table.reading.slot(5, &other, 2);
    table.step();
    assert!(table.deck.record().elsewhere().is_empty());
}

#[test]
fn a_kind_of_question_is_counted_over_the_night() {
    let mut table = Table::new(&[
        (1, permission(1, "npm test")),
        (2, permission(2, "npm test -- x")),
        (3, permission(3, "make")),
    ]);
    let card = |table: &Table| table.deck.current().and_then(Item::card).cloned();
    let first = card(&table).unwrap_or_else(|| panic!("card"));
    let repeat = first.repeat.clone().unwrap_or_else(|| panic!("repeat"));
    assert_eq!(table.deck.asked_tonight(&first, NOW_MS), 2);
    let earlier = [(repeat.key.clone(), NOW_MS - 1), (repeat.key, 1)];
    table.deck.record_mut().earlier([], earlier);
    assert_eq!(table.deck.asked_tonight(&first, NOW_MS), 4);
    assert_eq!(table.deck.asked_tonight(&first, 1 + 12 * 3_600_000), 3);
    let ticket = table.written("allow");
    let own = table.reading.answer_id(ticket);
    table
        .reading
        .slot(1, &settled(1, "received", Some(&own)), 3);
    table.step();
    assert_eq!(table.deck.asked_tonight(&first, NOW_MS), 4);
}

#[test]
fn an_unreadable_slot_is_shown_and_can_be_put_away() {
    let mut other = permission(1, "ls");
    other["v"] = 9.into();
    let mut table = Table::new(&[(5, other.clone())]);
    let content = table.deck.current().map(|item| item.content.clone());
    let want = Content::Unreadable {
        version: 1,
        reason: crate::ask::parse::Refusal::Version,
    };
    assert_eq!(content, Some(want));
    table.deck.dismiss(table.now);
    table.step();
    assert_eq!(table.deck.waiting(), 0);
    table.reading.slot(5, &Value::Null, 2);
    table.step();
    table.reading.slot(5, &other, 3);
    table.step();
    assert_eq!(table.deck.waiting(), 1, "another one");
}

#[test]
fn differences_name_the_parts() {
    let card = |value: &Value| crate::ask::test_support::card(value);
    let old = card(&permission(1, "ls"));
    assert_eq!(differences(&old, &card(&permission(1, "ls"))), []);
    let context = with_question(&permission(1, "ls"), |q| q["context"] = "x".into());
    assert_eq!(differences(&old, &card(&context)), [Part::Context]);
    let form = card(&form(1, 1));
    let parts = differences(&old, &form);
    assert!(parts.contains(&Part::Options) && parts.contains(&Part::Choices));
}
