//! One rule for every press: the whole of it in one generation, and that one
//! old enough.
use crate::ask::{
    deck::{
        Ending, Target,
        press::{Ignored, Press, Pressed},
    },
    test_support::{form, permission, recommend},
    test_table::Table,
};

fn choice(key: &str) -> Press {
    Press::Choice(key.into())
}

/// What changes what a press means or where it lands, one by one: a press of
/// that moment, one before it was painted and one right after it do nothing.
#[test]
fn every_change_begins_a_generation() {
    type Change = fn(&mut Table);
    let changes: [(&str, Change); 11] = [
        ("another version", |table| {
            table.reading.slot(7, &form(1, 2), 2);
            table.sync();
        }),
        ("a recommendation", |table| {
            let made = recommend(&form(1, 2), "stop", "low");
            table.reading.recommend(7, &made);
            table.sync();
        }),
        ("the field opens", |table| {
            table.deck.write_for(Some(Target::Ask(0)));
        }),
        ("the field closes", |table| {
            table.deck.write_for(Some(Target::Ask(0)));
            table.paint();
            table.pass(1000);
            table.deck.write_for(None);
        }),
        ("another question of the set", |table| {
            table.deck.turn_ask(true)
        }),
        ("another page", |table| table.deck.turn_page()),
        ("a note", |table| {
            let record = table.deck.record_mut();
            record.untold("pro-dev", "a".into(), Ending::Unseen);
        }),
        ("a sheet above it", |table| table.deck.covered(table.now)),
        ("the deck opens", |table| {
            table.deck.close(table.now);
            table.deck.open();
        }),
        ("the host is read again", |table| {
            table.lose();
            table.sync();
        }),
        ("buttons that stand elsewhere", |table| table.area[1] += 57),
    ];
    for (what, change) in changes {
        let mut table = Table::new(&[(7, form(1, 2)), (8, permission(2, "ls"))]);
        let down = table.finger(choice("stop"));
        let before = table.deck.ready(table.now);
        assert!(before.is_some(), "{what}");
        change(&mut table);
        table.paint();
        assert_eq!(
            table.lift(&down),
            Pressed::Ignored(Ignored::Stale),
            "{what}"
        );
        assert_eq!(table.deck.ready(table.now), None, "{what}");
        table.pass(399);
        assert_eq!(table.deck.ready(table.now), None, "{what}");
        table.pass(1);
        let after = table.deck.ready(table.now);
        assert!(after.is_some() && after != before, "{what}");
        assert_eq!(
            table.lift(&down),
            Pressed::Ignored(Ignored::Stale),
            "{what}"
        );
    }
}

/// A card that is no question has a key that names only its place. Another
/// question there is not the one the finger went down on.
#[test]
fn another_unreadable_question_is_another_generation() {
    let odd = |number: u64| {
        let mut value = permission(number, "ls");
        value["v"] = 9.into();
        value
    };
    let mut table = Table::new(&[(4, odd(1))]);
    let before = table.deck.ready(table.now);
    assert!(before.is_some());
    table.reading.slot(4, &odd(2), 2);
    table.sync();
    assert_eq!(table.deck.ready(table.now), None);
    table.deck.dismiss(table.now);
    assert_eq!(table.deck.waiting(), 1);
    table.look();
    let after = table.deck.ready(table.now);
    assert!(after.is_some() && after != before);
}
