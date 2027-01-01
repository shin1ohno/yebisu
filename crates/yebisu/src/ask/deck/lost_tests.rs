//! A press for an answer that did nothing changes what the next one does.
use super::*;

/// The card of `value` with No as the suggestion.
fn advised(value: &Value) -> Table {
    let mut table = Table::closed(&[(5, value.clone()), (6, permission(2, "make"))]);
    table.reading.recommend(5, &recommend(value, "stop", "low"));
    table.sync();
    table.deck.open();
    table.look();
    table
}

fn choice(key: &str) -> Press {
    Press::Choice(key.into())
}

const READ_FIRST: Pressed = Pressed::Armed(Caution::NotSaid);

/// Whatever the reason was, and until the card is left.
#[test]
fn return_is_read_first_after_a_press_that_did_nothing() {
    type Drop = fn(&mut Table) -> Ignored;
    let ways: [Drop; 4] = [
        |table| {
            table.area[2] += 1;
            table.paint();
            Ignored::TooSoon
        },
        |table| {
            let down = table.finger(choice("allow"));
            table.area[2] += 1;
            table.look();
            assert_eq!(table.lift(&down), Pressed::Ignored(Ignored::Stale));
            table.area[2] += 1;
            table.paint();
            Ignored::TooSoon
        },
        |table| {
            table.lose();
            table.step();
            Ignored::NotLive
        },
        |_| Ignored::Nothing,
    ];
    for drop in ways {
        let value = permission(1, "ls");
        let mut table = advised(&value);
        let why = drop(&mut table);
        let key = if why == Ignored::Nothing {
            "none"
        } else {
            "allow"
        };
        assert_eq!(table.choose(key), Pressed::Ignored(why));
        if why == Ignored::NotLive {
            table.reconnect(2);
            table.reading.slot(5, &value, 1);
            table.reading.slot(6, &permission(2, "make"), 1);
            table
                .reading
                .recommend(5, &recommend(&value, "stop", "low"));
            table.step();
        }
        table.look();
        for _ in 0..2 {
            assert_eq!(table.press(Press::Suggested), READ_FIRST, "{why:?}");
            let rows = table.deck.armed(table.now).map(|armed| armed.rows().len());
            assert!(rows.is_some_and(|rows| rows > 0), "{why:?}");
            assert!(table.deck.disarm());
            table.look();
        }
        // On another visit it is the suggestion again.
        table.deck.step(true, table.now);
        table.look();
        table.deck.step(false, table.now);
        table.look();
        assert_eq!(table.press(Press::Suggested), Pressed::Answered, "{why:?}");
    }
}

/// A number is what it says, and a press that was told why it did nothing is
/// none that was lost.
#[test]
fn other_presses_take_the_steps_they_took() {
    let mut table = advised(&permission(1, "ls"));
    table.area[2] += 1;
    table.paint();
    assert_eq!(table.choose("always"), Pressed::Ignored(Ignored::TooSoon));
    table.look();
    assert_eq!(table.choose("allow"), Pressed::Answered);
    let mut table = Table::new(&[(5, form(1, 2))]);
    assert_eq!(
        table.press(Press::Suggested),
        Pressed::Ignored(Ignored::Incomplete)
    );
    for (ask, option) in [(0, 0), (1, 1)] {
        table.look();
        assert_eq!(table.press(Press::Option { ask, option }), Pressed::Picked);
    }
    table.look();
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
}

/// A refusal of a form is read first as well; giving it back to its terminal
/// is no answer.
#[test]
fn a_form_is_refused_after_it_was_read() {
    let lost = || {
        let mut table = Table::new(&[(5, form(1, 2))]);
        let option = Press::Option { ask: 0, option: 0 };
        table.area[2] += 1;
        table.paint();
        assert_eq!(table.press(option), Pressed::Ignored(Ignored::TooSoon));
        table.look();
        table
    };
    let mut table = lost();
    assert_eq!(table.choose("stop"), READ_FIRST);
    table.look();
    assert_eq!(table.press(Press::Confirm), Pressed::Answered);
    assert_eq!(lost().choose("release"), Pressed::Answered);
}

/// An armed choice is taken back by the press for another one that did
/// nothing, not by one for itself.
#[test]
fn a_lost_press_for_another_choice_takes_the_armed_one_back() {
    let armed = |table: &mut Table| {
        assert!(matches!(table.choose("allow"), Pressed::Armed(_)));
        table.area[2] += 1;
        table.paint();
    };
    let soon = Pressed::Ignored(Ignored::TooSoon);
    for press in [choice("allow"), Press::Suggested, Press::Confirm] {
        let mut table = advised(&permission(1, "rm -rf build"));
        armed(&mut table);
        assert_eq!(table.press(press), soon);
        table.look();
        assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    }
    let mut table = advised(&permission(1, "rm -rf build"));
    armed(&mut table);
    assert_eq!(table.choose("stop"), soon);
    assert!(table.deck.armed(table.now).is_none());
    table.look();
    // Return meant the second step, and never the suggestion.
    assert_eq!(
        table.press(Press::Suggested),
        Pressed::Ignored(Ignored::TwoSteps)
    );
    // So does the first Escape, whenever it comes.
    table.pass(5000);
    assert!(!table.deck.disarm());
    assert!(table.deck.was_unarmed());
    assert!(!table.deck.was_unarmed());
}
