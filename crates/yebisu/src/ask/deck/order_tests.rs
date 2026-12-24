//! The order of a night's cards.
use crate::ask::{
    test_support::{edit, form, permission, with_card},
    test_table::Table,
};
use serde_json::Value;

/// `value` of another project, asked in agent session `session`.
fn of(value: &Value, project: &str, session: &str) -> Value {
    with_card(value, |card| {
        card["project"] = project.into();
        card["agent_session"] = session.into();
    })
}

fn long(number: u64) -> Value {
    edit(number, "/w/app/a.rs", &[("+", "x"); 40])
}

fn order(values: &[Value]) -> Vec<u64> {
    let slots = values
        .iter()
        .enumerate()
        .map(|(slot, value)| (u8::try_from(slot).unwrap_or_default(), value.clone()))
        .collect::<Vec<_>>();
    Table::new(&slots).ids()
}

#[test]
fn quick_cards_come_first_by_project() {
    let values = [
        long(1),
        of(&permission(2, "ls"), "web", "b"),
        of(&permission(3, "make"), "app", "a"),
        of(&form(4, 1), "web", "c"),
        edit(5, "/w/app/a.rs", &[("+", "x")]),
    ];
    // The project of the oldest quick or long card leads.
    assert_eq!(order(&values), [3, 5, 2, 4, 1]);
}

#[test]
fn a_session_keeps_its_own_order() {
    let values = [
        of(&permission(1, "ls"), "app", "a"),
        of(&long(2), "app", "a"),
        of(&permission(3, "make"), "app", "a"),
        of(&permission(4, "pwd"), "app", "b"),
    ];
    assert_eq!(order(&values), [1, 4, 2, 3]);
}

#[test]
fn the_same_command_comes_again_at_once() {
    let values = [
        of(&permission(1, "npm ci"), "app", "a"),
        of(&permission(2, "ls"), "app", "b"),
        of(&permission(3, "npm ci"), "web", "c"),
        // Its session asks something else first.
        of(&permission(4, "pwd"), "x", "d"),
        of(&permission(5, "npm ci"), "x", "d"),
    ];
    assert_eq!(order(&values), [1, 3, 2, 4, 5]);
}

#[test]
fn a_new_card_joins_the_end_of_its_pass() {
    let mut table = Table::new(&[(1, permission(4, "ls")), (2, long(5))]);
    table.reading.slot(3, &permission(1, "make"), 1);
    table.reading.slot(4, &permission(2, "pwd"), 1);
    table.step();
    assert_eq!((table.current(), table.ids()), (Some(4), vec![4, 1, 2, 5]));
    // Never before the card on the screen.
    for _ in 0..3 {
        table.deck.step(true, table.now);
    }
    assert_eq!(table.current(), Some(5));
    table.reading.slot(5, &permission(6, "id"), 1);
    table.step();
    assert_eq!(table.ids(), [4, 1, 2, 5, 6]);
}

#[test]
fn later_goes_around_and_back() {
    let mut table = Table::new(&[(1, permission(1, "ls")), (2, permission(2, "make"))]);
    table.deck.step(true, table.now);
    assert_eq!(table.current(), Some(2));
    table.deck.step(true, table.now);
    assert_eq!(table.current(), Some(1));
    table.deck.step(false, table.now);
    assert_eq!(table.current(), Some(2));
    // The one left for later comes after the last.
    table.paint();
    table.pass(1000);
    table.choose("stop");
    assert_eq!(table.current(), Some(1));
}
