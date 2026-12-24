//! What a press does: only for the card it went down on, not at once, and in
//! two different steps where it can do harm.
use super::*;
use crate::ask::{
    test_support::{digest_of, edit, form, permission, recommend, with_card, with_question},
    test_table::Table,
};
use serde_json::{Value, json};

fn shown(value: &Value) -> Table {
    Table::new(&[(7, value.clone())])
}

/// With a recommendation that was there before the card was.
fn advised(value: &Value, made: &Value) -> Table {
    let mut table = Table::closed(&[(7, value.clone())]);
    table.reading.recommend(7, made);
    table.sync();
    table.deck.open();
    table.paint();
    table.pass(1000);
    table
}

fn choice(key: &str) -> Press {
    Press::Choice(key.into())
}

fn ignored(ignored: Ignored) -> Pressed {
    Pressed::Ignored(ignored)
}

/// The reply of the answer just held.
fn reply(table: &mut Table) -> Reply {
    let mut held = table.deck.release_held();
    assert_eq!(held.len(), 1, "one answer");
    held.remove(0).reply
}

#[test]
fn a_card_takes_no_press_before_it_was_seen_for_a_moment() {
    let mut table = Table::closed(&[(7, permission(1, "ls"))]);
    table.deck.open();
    table.pass(5000);
    assert_eq!(
        table.choose("allow"),
        ignored(Ignored::TooSoon),
        "not painted"
    );
    table.paint();
    table.pass(399);
    assert_eq!(table.choose("allow"), ignored(Ignored::TooSoon));
    table.pass(1);
    assert_eq!(table.choose("allow"), Pressed::Answered);
}

#[test]
fn a_quick_second_press_does_not_reach_the_next_card() {
    let mut table = Table::new(&[(1, permission(1, "ls")), (2, permission(2, "make"))]);
    assert_eq!(table.choose("allow"), Pressed::Answered);
    assert_eq!(table.choose("allow"), ignored(Ignored::TooSoon));
    table.paint();
    table.pass(200);
    assert_eq!(table.choose("allow"), ignored(Ignored::TooSoon));
    assert_eq!(table.deck.held(), 1);
}

#[test]
fn a_press_belongs_to_the_card_it_went_down_on() {
    let mut table = Table::new(&[(1, permission(1, "ls")), (2, permission(2, "make"))]);
    let down = table.deck.down(choice("allow"), table.now);
    let down = down.unwrap_or_else(|e| panic!("{e:?}"));
    // The finger rests while a key answers the card.
    table.choose("stop");
    table.paint();
    table.pass(5000);
    let up = table.deck.up(&down, "", table.now);
    assert_eq!(up, ignored(Ignored::Stale));
    assert_eq!(reply(&mut table), Reply::choice("stop", None));
}

#[test]
fn a_lasting_permission_takes_two_different_steps() {
    let mut table = shown(&permission(1, "npm test"));
    let armed = Pressed::Armed(Caution::Lasting);
    assert_eq!(table.press(Press::Confirm), ignored(Ignored::Nothing));
    assert_eq!(table.choose("always"), armed);
    table.pass(1000);
    assert_eq!(table.choose("always"), armed, "the same press never sends");
    table.pass(5999);
    assert_eq!(table.press(Press::Confirm), Pressed::Answered);
    assert_eq!(reply(&mut table), Reply::choice("always", None));
}

#[test]
fn an_armed_choice_does_not_wait_for_ever() {
    let mut table = shown(&permission(1, "npm test"));
    table.choose("always");
    table.pass(6000);
    assert!(table.deck.expire(table.now));
    assert_eq!(table.press(Press::Confirm), ignored(Ignored::Nothing));
    // Another choice in between takes its place.
    table.choose("always");
    assert_eq!(table.choose("allow"), Pressed::Answered);
    assert_eq!(reply(&mut table).choice, "allow");
}

#[test]
fn return_confirms_and_never_chooses_what_takes_two_steps() {
    let value = permission(1, "rm -rf build");
    let mut table = advised(&value, &recommend(&value, "allow", "low"));
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::TwoSteps));
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::Flagged));
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    assert_eq!(reply(&mut table).choice, "allow");
    let value = permission(1, "npm test");
    let mut table = advised(&value, &recommend(&value, "always", "low"));
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
}

#[test]
fn what_deserves_a_second_look_takes_two_steps_to_run_and_one_to_stop() {
    let plain = permission(1, "ls");
    let with = |change: &dyn Fn(&mut Value)| with_question(&plain, change);
    let high = |table: &mut Table| assert_eq!(table.choose("stop"), Pressed::Answered);
    let cases = [
        (
            with(&|q| q["command"] = "ls \u{202e}x".into()),
            Caution::Marks,
        ),
        (
            with(&|q| q["network"] = json!("evil.example")),
            Caution::Marks,
        ),
        (permission(1, "git push origin main"), Caution::Flagged),
        (
            with(&|q| q["warnings"] = json!([{"code": "outside_project", "path": "/etc"}])),
            Caution::HighRisk,
        ),
        (
            with(&|q| q["terminal_text"] = "ls\n⚠ unusual\n1. Yes".into()),
            Caution::HighRisk,
        ),
        (
            with_card(&plain, |card| card["scope"] = 1.into()),
            Caution::Marks,
        ),
    ];
    for (value, caution) in cases {
        let mut table = shown(&value);
        assert_eq!(table.choose("allow"), Pressed::Armed(caution), "{value}");
        high(&mut table);
    }
    let mut table = advised(&plain, &recommend(&plain, "allow", "high"));
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::HighRisk));
    // A recommendation can add a step, never take one away.
    let push = permission(1, "git push");
    let mut table = advised(&push, &recommend(&push, "allow", "low"));
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::Flagged));
}

#[test]
fn what_was_not_on_the_screen_takes_two_steps() {
    let command = (0..50).map(|n| format!("echo {n}\n")).collect::<String>();
    let value = permission(1, &command);
    let mut table = Table::closed(&[(7, value.clone())]);
    table.deck.open();
    // Only the first rows are in sight.
    table
        .deck
        .painted(table.now, (0..11).map(|row| (row, true, true)));
    table.pass(1000);
    assert_eq!(table.deck.unseen(), (40, 50));
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::NotSeen(40)));
    // A row that is taller than the pane: its top, then its bottom.
    let rest = |top: bool| (11..51).map(move |row| (row, top, !top));
    assert!(table.deck.painted(table.now, rest(true)));
    assert_eq!(table.deck.unseen().0, 40);
    assert!(table.deck.painted(table.now, rest(false)));
    assert!(!table.deck.painted(table.now, rest(false)), "no news");
    assert_eq!(table.choose("allow"), Pressed::Answered);
}

#[test]
fn a_recommendation_reads_a_long_diff_before_the_owner() {
    let value = edit(1, "/w/app/a.rs", &[("+", "x"); 40]);
    let open = |made: Option<Value>| {
        let mut table = Table::closed(&[(7, value.clone())]);
        if let Some(made) = made {
            table.reading.recommend(7, &made);
            table.sync();
        }
        table.deck.open();
        table.deck.painted(table.now, []);
        table.pass(1000);
        table
    };
    let mut table = open(None);
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::NotSeen(40)));
    let mut table = open(Some(recommend(&value, "allow", "low")));
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
}

#[test]
fn text_goes_with_a_choice_that_takes_it_and_is_never_dropped() {
    let mut table = shown(&permission(1, "npm test"));
    let tell = Target::Choice("tell".into());
    assert_eq!(table.choose("tell"), Pressed::Write(tell.clone()));
    assert_eq!(table.deck.reply_target(), Some(tell.clone()));
    let words = "  先に lint を  ";
    let left = table.press_with(choice("allow"), words);
    assert_eq!(left, ignored(Ignored::TextLeft));
    assert_eq!(
        table.press_with(Press::Text, words),
        ignored(Ignored::Nothing)
    );
    table.deck.write_for(Some(tell.clone()));
    assert_eq!(table.press(Press::Text), Pressed::Write(tell));
    assert_eq!(table.press_with(Press::Text, words), Pressed::Answered);
    let sent = Reply::choice("tell", Some("先に lint を".into()));
    assert_eq!(reply(&mut table), sent);
}

#[test]
fn a_drafted_reply_goes_with_its_choice() {
    let value = permission(1, "npm test");
    let mut made = recommend(&value, "tell", "medium");
    made["text"] = "Run lint first.".into();
    let sent = Reply::choice("tell", Some("Run lint first.".into()));
    for press in [choice("tell"), Press::Suggested] {
        let mut table = advised(&value, &made);
        assert_eq!(table.press(press), Pressed::Answered);
        assert_eq!(reply(&mut table), sent);
    }
    // Without words there is nothing to propose, and a Yes takes none.
    let mut table = advised(&value, &recommend(&value, "tell", "low"));
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
    made["choice"] = "allow".into();
    let mut table = advised(&value, &made);
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
}

fn given(options: &[usize], text: &str) -> Given {
    Given {
        options: options.to_vec(),
        text: text.into(),
    }
}

#[test]
fn one_press_answers_a_single_question() {
    let mut table = shown(&form(1, 1));
    let pick = table.deck.number(2).unwrap_or_else(|| panic!("option"));
    assert_eq!(pick, Press::Option { ask: 0, option: 1 });
    assert_eq!(
        table.press_with(pick.clone(), "x"),
        ignored(Ignored::TextLeft)
    );
    assert_eq!(table.press(pick), Pressed::Answered);
    assert_eq!(table.deck.last_held(), Some(("Postgres", "app")));
    assert_eq!(reply(&mut table), Reply::answers(vec![given(&[1], "")]));
    // The digits are the options alone.
    let mut table = shown(&form(1, 1));
    assert_eq!(table.deck.number(3), None);
    assert_eq!(table.deck.reply_target(), Some(Target::Ask(0)));
    table.deck.write_for(Some(Target::Ask(0)));
    assert_eq!(table.press_with(Press::Text, "MariaDB"), Pressed::Answered);
    assert_eq!(
        reply(&mut table),
        Reply::answers(vec![given(&[], "MariaDB")])
    );
}

#[test]
fn a_set_is_sent_when_every_question_is_answered() {
    let mut table = shown(&form(1, 2));
    let option = |ask, option| Press::Option { ask, option };
    let incomplete = ignored(Ignored::Incomplete);
    assert_eq!(table.press(Press::Submit), incomplete);
    assert_eq!(table.press(option(0, 0)), Pressed::Picked);
    assert_eq!(table.deck.draft().active, 1, "on to the next question");
    assert_eq!(table.press(Press::Suggested), incomplete);
    for place in [1, 0, 1, 1] {
        assert_eq!(table.press(option(1, place)), Pressed::Picked);
    }
    table.deck.write_for(Some(Target::Ask(1)));
    assert_eq!(table.press_with(Press::Text, "e2e は後で"), Pressed::Picked);
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    assert_eq!(
        table.deck.last_held().map(|l| l.0),
        Some("SQLite; unit, e2e, e2e は後で")
    );
    let want = vec![given(&[0], ""), given(&[0, 1], "e2e は後で")];
    assert_eq!(reply(&mut table), Reply::answers(want));
}

#[test]
fn a_set_comes_ticked_until_the_owner_changes_it() {
    let value = form(1, 2);
    let mut made = recommend(&value, "answer", "low");
    made["answers"] = json!([{"options": [1], "text": ""}, {"options": [0], "text": ""}]);
    let mut table = advised(&value, &made);
    assert!(table.deck.draft().picked(0, 1) && table.deck.draft().picked(1, 0));
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    let held = table.deck.release_held().remove(0);
    assert_eq!(held.as_recommended, Some(true));
    assert_eq!(held.reply.answers, [given(&[1], ""), given(&[0], "")]);
    // A late one leaves the owner's own ticks alone.
    let mut table = shown(&value);
    table.press(Press::Option { ask: 0, option: 0 });
    table.reading.recommend(7, &made);
    table.sync();
    assert!(table.deck.draft().picked(0, 0) && !table.deck.draft().answered(1));
}

#[test]
fn a_recommendation_is_taken_only_as_the_card_can_take_it() {
    let value = form(1, 2);
    let card = crate::ask::test_support::card(&value);
    let takes = |answers: Value| {
        let mut made = recommend(&value, "answer", "low");
        made["answers"] = answers;
        let made = crate::ask::parse::recommendation(&made);
        let made = made.unwrap_or_else(|e| panic!("{e}"));
        made.and_then(|made| recommended(&card, &made)).is_some()
    };
    let one = json!({"options": [0], "text": ""});
    assert!(takes(json!([one, {"options": [0, 1], "text": ""}])));
    for wrong in [
        json!([]),
        json!([one]),
        json!([{"options": [2], "text": ""}, one]),
        json!([{"options": [0, 1], "text": ""}, one]),
        json!([one, {"options": [], "text": ""}]),
        json!([one, {"options": [1, 0], "text": ""}]),
    ] {
        assert!(!takes(wrong.clone()), "{wrong}");
    }
    let value = permission(1, "ls");
    let mut other = recommend(&value, "allow", "low");
    other["digest"] = digest_of(&permission(1, "rm x")).into();
    for made in [
        recommend(&value, "release", "low"),
        recommend(&value, "allow-2", "low"),
        recommend(&value, "answer", "low"),
        other,
    ] {
        let card = crate::ask::test_support::card(&value);
        let made = crate::ask::parse::recommendation(&made);
        let made = made.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(made.and_then(|made| recommended(&card, &made)), None);
    }
}

#[test]
fn numbers_are_the_agents_own_where_it_gave_some() {
    let numbers = |value: &Value| {
        let card = crate::ask::test_support::card(value);
        numbered(&card, 0)
            .into_iter()
            .map(|n| match n.press {
                Press::Choice(key) => (n.number, n.own, key),
                other => (n.number, n.own, format!("{other:?}")),
            })
            .collect::<Vec<_>>()
    };
    let named = |list: &[(u8, bool, &str)]| {
        list.iter()
            .map(|(number, own, key)| (*number, *own, (*key).to_owned()))
            .collect::<Vec<_>>()
    };
    let read = with_card(&permission(1, "ls"), |card| {
        card["terminal_only"] = json!([{"n": 4, "label": "Yes, all"}]);
    });
    let want = named(&[
        (1, true, "allow"),
        (2, true, "always"),
        (3, true, "stop"),
        (5, false, "tell"),
    ]);
    assert_eq!(numbers(&read), want);
    let unread = with_card(&permission(1, "ls"), |card| {
        for choice in card["choices"].as_array_mut().into_iter().flatten() {
            choice["n"] = Value::Null;
        }
    });
    let want = named(&[
        (1, false, "allow"),
        (2, false, "always"),
        (3, false, "stop"),
        (4, false, "tell"),
    ]);
    assert_eq!(numbers(&unread), want);
}
