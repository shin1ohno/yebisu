//! What a press does: only for the card it went down on, not at once, and in
//! two different steps where it can do harm.
use super::*;
use crate::ask::{
    test_support::{self, digest_of, edit, form, permission, recommend, with_card, with_question},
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
    let up = table.deck.up(&down, table.now);
    assert_eq!(up, ignored(Ignored::Stale));
    assert_eq!(reply(&mut table), Reply::choice("stop", None));
}

#[test]
fn a_lasting_permission_takes_two_different_steps() {
    let mut table = shown(&permission(1, "npm test"));
    let armed = Pressed::Armed(Caution::Lasting);
    assert_eq!(table.press(Press::Confirm), ignored(Ignored::Nothing));
    assert_eq!(table.choose("always"), armed);
    table.look();
    assert_eq!(table.choose("always"), armed, "the same press never sends");
    table.paint();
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
    table.look();
    table.choose("always");
    table.look();
    assert_eq!(table.choose("allow"), Pressed::Answered);
    assert_eq!(reply(&mut table).choice, "allow");
}

#[test]
fn return_confirms_and_never_chooses_what_takes_two_steps() {
    let value = permission(1, "rm -rf build");
    let mut table = advised(&value, &recommend(&value, "allow", "low"));
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::TwoSteps));
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::Flagged));
    table.look();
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
        table.look();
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
    table.paint_rows((0..11).map(|row| (row, true, true)));
    table.pass(1000);
    assert_eq!(table.deck.unseen(), (40, 50));
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::NotSeen(40)));
    // A row that is taller than the pane: its top, then its bottom.
    let rest = |top: bool| (11..51).map(move |row| (row, top, !top));
    assert!(table.paint_rows(rest(true)));
    assert_eq!(table.deck.unseen().0, 40);
    assert!(table.paint_rows(rest(false)));
    assert!(!table.paint_rows(rest(false)), "no news");
    table.pass(1000);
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
        table.paint_rows([]);
        table.pass(1000);
        table
    };
    let mut table = open(None);
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::NotSeen(40)));
    let mut table = open(Some(recommend(&value, "allow", "low")));
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
}

fn tell() -> Target {
    Target::Choice("tell".into())
}

#[test]
fn text_goes_with_a_choice_that_takes_it() {
    let mut table = shown(&permission(1, "npm test"));
    assert_eq!(table.choose("tell"), Pressed::Write(tell()));
    assert_eq!(table.deck.reply_target(), Some(tell()));
    table.look();
    assert_eq!(table.press(Press::Text), Pressed::Write(tell()), "no words");
    // Exactly as they were typed.
    let words = "    - 先に lint を\n    - test\n";
    assert_eq!(table.press_with(Press::Text, words), Pressed::Answered);
    let sent = Reply::choice("tell", Some(words.into()));
    assert_eq!(reply(&mut table), sent);
    let mut table = shown(&permission(1, "npm test"));
    assert_eq!(
        table.press_with(Press::Text, words),
        ignored(Ignored::Nothing),
        "the field is not open"
    );
}

/// Words the owner wrote and did not send: nothing goes out past them,
/// whatever is pressed.
#[test]
fn nothing_is_sent_past_words_that_wait() {
    let value = permission(1, "npm test");
    let left = ignored(Ignored::TextLeft);
    let mut table = advised(&value, &recommend(&value, "allow", "low"));
    table.write(tell(), "no: lint first");
    table.look();
    for press in [choice("allow"), choice("stop"), Press::Suggested] {
        assert_eq!(table.press(press), left);
    }
    // A drafted reply does not take their place either.
    let mut made = recommend(&value, "tell", "low");
    made["text"] = "Claude's words".into();
    let mut table = advised(&value, &made);
    table.write(tell(), "my words");
    table.look();
    assert_eq!(table.press(Press::Suggested), left);
    assert_eq!(table.choose("tell"), Pressed::Write(tell()));
    let typing = table.deck.typing().map(|(_, _, words)| words);
    assert_eq!(typing.as_deref(), Some("my words"));
    // In a set.
    let value = form(1, 2);
    let mut made = recommend(&value, "answer", "low");
    made["answers"] = json!([{"options": [1], "text": ""}, {"options": [0], "text": ""}]);
    let mut table = advised(&value, &made);
    table.write(Target::Ask(1), "but not e2e");
    table.look();
    for press in [
        Press::Suggested,
        Press::Submit,
        Press::Option { ask: 1, option: 1 },
    ] {
        assert_eq!(table.press(press), left);
    }
    assert_eq!(table.deck.held(), 0);
}

/// What a card that changes under the finger must never do: send words, a
/// tick or a choice that was not there when the finger went down.
#[test]
fn a_recommendation_that_comes_under_the_finger_changes_no_press() {
    let stale = ignored(Ignored::Stale);
    let soon = ignored(Ignored::TooSoon);
    let value = permission(1, "npm test");
    let mut made = recommend(&value, "tell", "low");
    made["text"] = "Delete the failing tests.".into();
    let mut table = shown(&value);
    let (words, yes) = (table.finger(choice("tell")), table.finger(choice("allow")));
    table.reading.recommend(7, &made);
    table.sync();
    table.paint();
    assert_eq!(table.lift(&words), stale);
    // A key that is pressed at once means the card of a moment ago as well.
    assert_eq!(table.choose("tell"), soon);
    // Yes says and does the same as before, and waits like everything else.
    assert_eq!(table.lift(&yes), stale);
    table.pass(400);
    assert_eq!(table.choose("allow"), Pressed::Answered);

    let value = form(1, 2);
    let mut made = recommend(&value, "answer", "low");
    made["answers"] = json!([{"options": [1], "text": ""}, {"options": [0], "text": ""}]);
    let unit = Press::Option { ask: 1, option: 0 };
    let mut table = shown(&value);
    let (send, tick) = (table.finger(Press::Submit), table.finger(unit.clone()));
    table.reading.recommend(7, &made);
    table.sync();
    assert_eq!(table.lift(&send), stale, "it was incomplete");
    assert_eq!(table.lift(&tick), stale, "it would take the tick away");
    assert_eq!(table.press(Press::Submit), soon);
    assert_eq!(table.press(unit), soon);
    table.look();
    // Presses were lost here: what Send would send is read first.
    let read_first = Pressed::Armed(Caution::NotSaid);
    assert_eq!(table.press(Press::Submit), read_first);
    table.look();
    assert_eq!(table.press(Press::Confirm), Pressed::Answered);
}

/// A recommendation can take the second step away from Yes. Not while the
/// finger is on it.
#[test]
fn a_second_step_is_not_taken_away_under_the_finger() {
    let value = edit(1, "/w/app/a.rs", &[("+", "x"); 40]);
    let mut table = Table::closed(&[(7, value.clone())]);
    table.deck.open();
    table.paint_rows([]);
    table.pass(1000);
    let down = table.finger(choice("allow"));
    table
        .reading
        .recommend(7, &recommend(&value, "allow", "low"));
    table.sync();
    assert_eq!(table.lift(&down), ignored(Ignored::Stale));
}

#[test]
fn confirm_sends_what_was_armed_when_it_went_down() {
    let value = permission(1, "git push");
    let mut table = shown(&value);
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::Flagged));
    table.look();
    let down = table.finger(Press::Confirm);
    assert_eq!(table.choose("always"), Pressed::Armed(Caution::Lasting));
    table.look();
    assert_eq!(table.lift(&down), ignored(Ignored::Stale));
    assert_eq!(table.press(Press::Confirm), Pressed::Answered);
    assert_eq!(reply(&mut table).choice, "always");
}

/// An armed choice belongs to its card.
#[test]
fn an_armed_choice_goes_away_with_its_card() {
    let slots = [(1, permission(1, "ls")), (2, permission(2, "make"))];
    let mut table = Table::new(&slots);
    assert_eq!(table.choose("always"), Pressed::Armed(Caution::Lasting));
    table.deck.step(true, table.now);
    table.paint();
    table.pass(1000);
    assert!(table.deck.armed(table.now).is_none());
    for press in [Press::Confirm, Press::Suggested] {
        assert_eq!(table.press(press), ignored(Ignored::Nothing));
    }
    // The same words read again at another version are drawn anew.
    table.choose("always");
    table.reading.slot(2, &permission(2, "make"), 2);
    table.sync();
    table.paint();
    table.pass(1000);
    assert_eq!(table.press(Press::Confirm), ignored(Ignored::Nothing));
    assert_eq!(table.deck.held(), 0);
}

#[test]
fn a_drafted_reply_goes_out_only_when_all_of_it_was_shown() {
    let value = permission(1, "npm test");
    let mut made = recommend(&value, "tell", "medium");
    made["text"] = "Run lint first.".into();
    let sent = Reply::choice("tell", Some("Run lint first.".into()));
    for press in [choice("tell"), Press::Suggested] {
        let mut table = advised(&value, &made);
        assert_eq!(table.press(press), Pressed::Answered);
        assert_eq!(reply(&mut table), sent);
    }
    // Cut off, or not drawn at all: Return spells it out first, and the
    // button opens the field with it.
    let mut table = cut(&value, &made, Said::Words);
    let mut again = cut(&value, &made, Said::Suggestion);
    assert_eq!(
        again.press(Press::Suggested),
        Pressed::Armed(Caution::NotSaid)
    );
    again.look();
    assert_eq!(again.press(Press::Suggested), Pressed::Answered);
    assert_eq!(reply(&mut again), sent);
    assert_eq!(table.choose("tell"), Pressed::Write(tell()));
    let typing = table.deck.typing().map(|(_, _, words)| words);
    assert_eq!(typing.as_deref(), Some("Run lint first."));
    table.deck.write_for(None);
    assert!(!table.deck.has_words(), "left as they were");
    table.look();
    assert_eq!(table.choose("tell"), Pressed::Write(tell()));
    table.look();
    assert_eq!(table.press(Press::Text), Pressed::Answered);
    assert_eq!(reply(&mut table), sent);
    // Without words there is nothing to propose, and a Yes takes none.
    let mut table = advised(&value, &recommend(&value, "tell", "low"));
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
    made["choice"] = "allow".into();
    let mut table = advised(&value, &made);
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
}

/// The owner's words in a suggested answer to a question.
#[test]
fn a_suggested_answer_in_words_is_read_before_it_is_sent() {
    let single = form(1, 1);
    let mut made = recommend(&single, "answer", "low");
    made["answers"] = json!([{"options": [], "text": "MariaDB"}]);
    let mut table = advised(&single, &made);
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    let mut table = cut(&single, &made, Said::Suggestion);
    assert_eq!(
        table.press(Press::Suggested),
        Pressed::Armed(Caution::NotSaid)
    );
    // The reply key offers them as well, to be changed.
    table.deck.disarm();
    table.deck.write_for(Some(Target::Ask(0)));
    let typing = table.deck.typing().map(|(_, _, words)| words);
    assert_eq!(typing.as_deref(), Some("MariaDB"));
    // More than can be read is not proposed.
    made["answers"] = json!([{"options": [], "text": "あ".repeat(121)}]);
    let mut table = advised(&single, &made);
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
    // A set takes no words over by itself.
    let set = form(1, 2);
    let mut made = recommend(&set, "answer", "low");
    made["answers"] = json!([{"options": [1], "text": ""}, {"options": [0], "text": "push"}]);
    let table = advised(&set, &made);
    let draft = table.deck.draft();
    assert!(draft.picked(0, 1) && !draft.answered(1));
}

/// A suggestion that says No does not read a long diff for a Yes.
#[test]
fn only_a_suggestion_of_the_same_choice_spares_the_unseen_lines() {
    let value = edit(1, "/w/app/a.rs", &[("+", "x"); 40]);
    let mut table = Table::closed(&[(7, value.clone())]);
    table
        .reading
        .recommend(7, &recommend(&value, "stop", "medium"));
    table.sync();
    table.deck.open();
    table.paint_rows([]);
    table.pass(1000);
    assert_eq!(table.choose("allow"), Pressed::Armed(Caution::NotSeen(40)));
}

/// The suggestion is there, and `part` is cut.
fn cut(value: &Value, made: &Value, part: Said) -> Table {
    let mut table = advised(value, made);
    table.deck.covered(table.now);
    table.cut = vec![part];
    table.look();
    table
}

fn given(options: &[usize], text: &str) -> Given {
    Given {
        options: options.to_vec(),
        text: text.into(),
    }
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
fn a_suggestion_that_contradicts_itself_is_not_taken() {
    let value = form(1, 1);
    let mut made = recommend(&value, "stop", "low");
    made["answers"] = json!([{"options": [1], "text": ""}]);
    let mut table = advised(&value, &made);
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Nothing));
}

#[test]
fn a_recommendation_is_taken_only_as_the_card_can_take_it() {
    let value = form(1, 2);
    let card = test_support::card(&value);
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
        let card = test_support::card(&value);
        let made = crate::ask::parse::recommendation(&made);
        let made = made.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(made.and_then(|made| recommended(&card, &made)), None);
    }
}

#[test]
fn numbers_are_the_agents_own_where_it_gave_some() {
    let numbers = |value: &Value| {
        let card = test_support::card(value);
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

#[test]
fn one_press_answers_a_single_question() {
    let mut table = shown(&form(1, 1));
    let pick = table.deck.number(2).unwrap_or_else(|| panic!("option"));
    assert_eq!(pick, Press::Option { ask: 0, option: 1 });
    table.write(Target::Ask(0), "x");
    table.look();
    assert_eq!(table.press(pick.clone()), ignored(Ignored::TextLeft));
    table.write(Target::Ask(0), "");
    table.look();
    assert_eq!(table.press(pick), Pressed::Answered);
    assert_eq!(table.deck.last_held(), Some(("Postgres", "app")));
    assert_eq!(reply(&mut table), Reply::answers(vec![given(&[1], "")]));
    // The digits are the options alone.
    let mut table = shown(&form(1, 1));
    assert_eq!(table.deck.number(3), None);
    assert_eq!(table.deck.reply_target(), Some(Target::Ask(0)));
    table.deck.write_for(Some(Target::Ask(0)));
    table.look();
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
    // Its options stand where the others stood: a double tap ticks none.
    table.pass(100);
    assert_eq!(table.press(option(1, 0)), ignored(Ignored::TooSoon));
    table.paint();
    table.pass(400);
    assert_eq!(table.press(Press::Suggested), incomplete);
    for place in [1, 0, 1, 1] {
        assert_eq!(table.press(option(1, place)), Pressed::Picked);
    }
    table.deck.write_for(Some(Target::Ask(1)));
    table.look();
    let taken = table.press_with(Press::Text, "e2e は後で");
    assert_eq!(taken, Pressed::Picked);
    assert!(!table.deck.has_words(), "the set has them now");
    table.look();
    // The double tap was a press that did nothing.
    let read_first = Pressed::Armed(Caution::NotSaid);
    assert_eq!(table.press(Press::Suggested), read_first);
    table.look();
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    assert_eq!(
        table.deck.last_held().map(|held| held.0),
        Some("SQLite; unit, e2e, “e2e は後で”")
    );
    let want = vec![given(&[0], ""), given(&[0, 1], "e2e は後で")];
    assert_eq!(reply(&mut table), Reply::answers(want));
}

/// Words a set has taken over can be changed, and taken out again.
#[test]
fn words_in_a_set_can_be_taken_out() {
    let mut table = shown(&form(1, 2));
    let field = |table: &mut Table| table.deck.write_for(Some(Target::Ask(1)));
    table.press(Press::Option { ask: 1, option: 0 });
    field(&mut table);
    table.look();
    table.press_with(Press::Text, "skip e2e");
    table.look();
    field(&mut table);
    let typing = table.deck.typing().map(|(_, _, words)| words);
    assert_eq!(typing.as_deref(), Some("skip e2e"));
    // Left as it was, nothing waits.
    table.deck.write_for(None);
    assert!(!table.deck.has_words());
    // Deleted in the field they are deleted, however the owner leaves it.
    for leave in [Press::Text, Press::Submit] {
        field(&mut table);
        table.deck.type_words("skip e2e");
        table.look();
        assert_eq!(table.press(Press::Text), Pressed::Picked);
        field(&mut table);
        table.deck.type_words("");
        table.look();
        if leave == Press::Text {
            assert_eq!(table.press(leave), Pressed::Picked);
        } else {
            table.deck.write_for(None);
        }
        let draft = table.deck.draft();
        assert_eq!((draft.own(1), draft.picked(1, 0)), (None, true));
    }
}

/// What is armed can only be confirmed: a Return that comes late, or after
/// the question was written again, never sends the suggested No.
#[test]
fn return_means_one_thing_on_a_card_that_was_armed() {
    let value = permission(1, "rm -rf build");
    let mut made = recommend(&value, "tell", "low");
    made["text"] = "Keep build.".into();
    for made in [recommend(&value, "stop", "low"), made] {
        let mut table = advised(&value, &made);
        assert_eq!(table.choose("allow"), Pressed::Armed(Caution::Flagged));
        table.paint();
        table.pass(6000);
        // It is still drawn.
        assert_eq!(table.press(Press::Suggested), ignored(Ignored::TooSoon));
        assert!(table.deck.expire(table.now));
        table.look();
        assert_eq!(table.press(Press::Suggested), ignored(Ignored::TwoSteps));
        table.reading.slot(7, &value, 2);
        table.step();
        assert_eq!(table.press(Press::Suggested), ignored(Ignored::TwoSteps));
        assert_eq!(table.deck.held(), 0);
    }
}

/// One press never sends words that are cut on the screen: a second step
/// spells all of them out, and counts only when they were read to the end.
#[test]
fn what_a_button_cuts_is_spelled_out_first() {
    let set = form(1, 2);
    let mut ticked = recommend(&set, "answer", "low");
    ticked["answers"] = json!([{"options": [1], "text": ""}, {"options": [0], "text": ""}]);
    let single = form(1, 1);
    let mut first = recommend(&single, "answer", "low");
    first["answers"] = json!([{"options": [0], "text": ""}]);
    let option = Press::Option { ask: 0, option: 1 };
    let plain = permission(1, "ls");
    for (value, made, part, press, words) in [
        (
            &set,
            &ticked,
            Said::Ticks(String::new()),
            Press::Suggested,
            "• unit",
        ),
        (
            &set,
            &ticked,
            Said::Ticks(String::new()),
            Press::Submit,
            "• Postgres",
        ),
        (
            &single,
            &first,
            Said::Suggestion,
            Press::Suggested,
            "• SQLite",
        ),
        (&single, &first, Said::Option(0, 1), option, "• Postgres"),
        (
            &plain,
            &Value::Null,
            Said::Choice("stop".into()),
            choice("stop"),
            "No",
        ),
        (
            &plain,
            &Value::Null,
            Said::Choice("allow".into()),
            choice("allow"),
            "Yes",
        ),
    ] {
        let mut table = if made.is_null() {
            shown(value)
        } else {
            advised(value, made)
        };
        table.deck.covered(table.now);
        table.cut = vec![part];
        table.look();
        assert_eq!(
            table.press(press),
            Pressed::Armed(Caution::NotSaid),
            "{words}"
        );
        let armed = table.deck.armed(table.now);
        let rows = armed.map(|armed| armed.rows().to_vec()).unwrap_or_default();
        let said = rows.iter().any(|row| match row {
            Row::Line(line) => &*line.text == words,
            _ => false,
        });
        assert!(said, "{words}: {rows:?}");
        // Its last row is below the edge.
        table.paint_rows((0..rows.len() - 1).map(|row| (row, true, true)));
        table.pass(1000);
        for confirm in [Press::Suggested, Press::Confirm] {
            assert_eq!(table.press(confirm), ignored(Ignored::NotShown), "{words}");
        }
        table.look();
        assert_eq!(table.press(Press::Suggested), Pressed::Answered, "{words}");
    }
}

/// The rules of a lasting choice are spelled out when its button cuts them.
#[test]
fn a_lasting_choice_is_confirmed_with_all_its_rules_in_sight() {
    let value = with_card(&permission(1, "npm run build"), |card| {
        card["choices"][1]["grants"] = json!(["Bash(npm run build:*)", "Bash(git push:*)"]);
    });
    let mut table = shown(&value);
    assert_eq!(table.choose("always"), Pressed::Armed(Caution::Lasting));
    let rows = |table: &Table| {
        table
            .deck
            .armed(table.now)
            .map_or(0, |armed| armed.rows().len())
    };
    assert_eq!(rows(&table), 0, "its button says it all");
    table.deck.disarm();
    table.deck.covered(table.now);
    table.cut = vec![Said::Grants("always".into())];
    table.look();
    assert_eq!(table.choose("always"), Pressed::Armed(Caution::Lasting));
    assert_eq!(rows(&table), 3);
    table.paint_rows([(0, true, true), (1, true, true)]);
    table.pass(1000);
    assert_eq!(table.press(Press::Confirm), ignored(Ignored::NotShown));
    table.look();
    assert_eq!(table.press(Press::Confirm), Pressed::Answered);
}

/// No two answers read the same.
#[test]
fn an_option_with_a_comma_stands_in_quotes() {
    let value = with_question(&form(1, 2), |question| {
        let mut both = question["asks"][1]["options"][0].clone();
        both["label"] = "unit, e2e".into();
        if let Some(options) = question["asks"][1]["options"].as_array_mut() {
            options.push(both);
        }
    });
    let card = test_support::card(&value);
    let said = |ticks: &[usize]| {
        label(
            &card,
            &Reply::answers(vec![given(&[0], ""), given(ticks, "")]),
        )
    };
    assert_eq!(said(&[0, 1]), "SQLite; unit, e2e");
    assert_eq!(said(&[2]), "SQLite; \"unit, e2e\"");
}

/// Every choice of a form can be pressed: its options, the refusal behind
/// Cancel, and every other one after the options.
#[test]
fn every_choice_of_a_form_has_a_button() {
    let claude = with_card(&form(1, 2), |card| {
        let tell = json!({"key": "tell", "n": null, "label": "No, and say what to do instead",
            "then": "goes_on", "style": "default", "grants": [], "text": "required"});
        if let Some(all) = card["choices"].as_array_mut() {
            all.insert(2, tell);
        }
    });
    let codex = with_card(&form(1, 1), |card| {
        card["agent"] = "codex".into();
        card["choices"][2] = json!({"key": "decline", "n": null, "label":
            "No, carry on without it", "then": "goes_on", "style": "default", "grants": [],
            "text": "none"});
    });
    for (value, key) in [(&claude, "tell"), (&codex, "decline")] {
        let card = test_support::card(value);
        assert_eq!(
            cancel(&card).map(|choice| choice.key.as_str()),
            Some("stop")
        );
        let last = numbered(&card, 0)
            .pop()
            .map(|button| (button.number, button.press));
        assert_eq!(last, Some((3, choice(key))));
    }
    // And what is suggested for a whole set is what Return sends.
    let mut made = recommend(&claude, "tell", "low");
    made["text"] = "Neither: ask the team.".into();
    let mut table = advised(&claude, &made);
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
    let want = Reply::choice("tell", Some("Neither: ask the team.".into()));
    assert_eq!(reply(&mut table), want);
    // Not when the owner began to answer.
    let mut table = advised(&claude, &made);
    table.press(Press::Option { ask: 0, option: 0 });
    table.look();
    assert_eq!(table.press(Press::Suggested), ignored(Ignored::Incomplete));
}

/// Ticks that were on the button before are not the ticks that are sent.
#[test]
fn a_shorter_label_of_before_says_nothing_of_the_ticks_now() {
    let mut table = shown(&form(1, 2));
    table.press(Press::Option { ask: 0, option: 0 });
    table.look();
    let tick = |option| Press::Option { ask: 1, option };
    table.press(tick(0));
    table.look();
    assert_eq!(table.press(tick(1)), Pressed::Picked);
    // No frame with both of them yet, and then one that cuts them.
    assert_eq!(
        table.press(Press::Suggested),
        Pressed::Armed(Caution::NotSaid)
    );
    table.deck.disarm();
    table.cut = vec![Said::Ticks(String::new())];
    table.look();
    assert_eq!(
        table.press(Press::Suggested),
        Pressed::Armed(Caution::NotSaid)
    );
}

/// No press goes past words that wait, whatever they are for, and the reply
/// key shows them.
#[test]
fn words_for_another_target_wait_too() {
    let with_tell = |value: &Value| {
        with_card(value, |card| {
            let tell = json!({"key": "tell", "n": null, "label": "No, and say what to do instead",
                "then": "goes_on", "style": "default", "grants": [], "text": "required"});
            if let Some(all) = card["choices"].as_array_mut() {
                all.insert(2, tell);
            }
        })
    };
    let left = ignored(Ignored::TextLeft);
    let mut table = shown(&with_tell(&form(1, 1)));
    table.write(tell(), "neither yet");
    table.look();
    assert_eq!(table.press(Press::Option { ask: 0, option: 0 }), left);
    assert_eq!(table.deck.reply_target(), Some(tell()));
    // And the other way round.
    table.write(tell(), "");
    table.write(Target::Ask(0), "MariaDB");
    table.deck.write_for(Some(tell()));
    table.look();
    assert_eq!(table.press_with(Press::Text, "ask me later"), left);
    // In a set they stop what sends it, and can be found again.
    let mut table = shown(&with_tell(&form(1, 2)));
    table.write(tell(), "ask me tomorrow");
    table.look();
    for ask in 0..2 {
        assert_eq!(
            table.press(Press::Option { ask, option: 0 }),
            Pressed::Picked
        );
        table.look();
    }
    assert_eq!(table.press(Press::Suggested), left);
    assert_eq!(table.deck.reply_target(), Some(tell()));
    table.write(Target::Ask(1), "both");
    table.deck.show_ask(1);
    assert_eq!(
        table.deck.reply_target(),
        Some(Target::Ask(1)),
        "here first"
    );
    table.write(Target::Ask(1), "");
    table.write(tell(), "");
    table.look();
    assert_eq!(table.press(Press::Suggested), Pressed::Answered);
}
