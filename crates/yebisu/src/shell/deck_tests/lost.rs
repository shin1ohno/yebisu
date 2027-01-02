//! Presses that did nothing. What follows them was meant for something else:
//! it sends nothing that the owner did not read first.
use super::{sets::*, *};
use gpui::TouchPhase::{Ended, Started};

/// The recorded night, and card `slot` of it with its recommendation.
fn slots() -> Vec<Value> {
    let night = include_str!("../../../fixtures/answer-deck/night.json");
    let night = serde_json::from_str::<Value>(night).unwrap_or_else(|e| panic!("{e}"));
    night["slots"].as_array().cloned().unwrap_or_default()
}

fn pair(slot: &Value) -> (Value, Value) {
    let (mut value, mut made) = (slot["value"].clone(), slot["recommendation"].clone());
    value["card"] = value["card"].to_string().into();
    made["v"] = 2.into();
    made["id"] = value["id"].clone();
    made["digest"] = digest_of(&value).into();
    (value, made)
}

fn night<'a>(cx: &'a mut TestAppContext, slot: &str) -> Test<'a> {
    let slots = slots();
    let slot = slots.iter().find(|one| one["slot"] == slot);
    let (value, made) = pair(slot.unwrap_or_else(|| panic!("no such card")));
    let mut test = connected(cx, "default", &[(3, value)]);
    test.open_with(1);
    test.resize(1194., 834.);
    test.recommend(3, made);
    test
}

/// The card of this command, which takes two steps for Yes, and No as the
/// suggestion.
pub(super) fn harmful() -> (Value, Value) {
    let value = permission(1, "rm -rf build");
    let made = recommend(&value, "stop", "low");
    (value, made)
}

impl Test<'_> {
    pub(super) fn rest(&mut self, ms: u64) {
        let until = clock::now() + Duration::from_millis(ms);
        while clock::now() < until {
            clock::pass(Duration::from_millis(10));
            self.wait("a poll", |_| true);
        }
    }

    /// The recommendation comes now, and is drawn.
    fn arrives(&mut self, slot: u8, made: &Value) {
        let name = crate::ask::recommendation_name(slot);
        self.host.doc().set_named(&name, made.clone());
        self.wait_still("the recommendation", |this| {
            let item = this.shell.deck.deck.current();
            item.is_some_and(|item| item.recommendation().is_some())
        });
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    /// Return sent nothing: it spelled out what it would send, if `read`.
    pub(super) fn unsent(&mut self, read: bool, case: &str) {
        assert_eq!((self.held(), self.written()), (0, Vec::new()), "{case}");
        assert_eq!(self.spelled(), read, "{case}");
    }

    pub(super) fn choice_sent(&mut self) -> String {
        let sent = self.sent(1);
        assert_eq!(sent.len(), 1);
        let choice = sent[0]["answer"]["choice"].as_str();
        choice.unwrap_or_default().to_owned()
    }
}

#[gpui::test]
fn return_behind_a_number_without_a_button_is_read_first(cx: &mut TestAppContext) {
    for (slot, number, pause) in [
        ("12", "1", 300),
        ("12", "1", 1600),
        ("23", "1", 450),
        ("07", "2", 450),
        ("21", "2", 450),
        ("09", "3", 450),
    ] {
        let mut test = night(cx, slot);
        test.keys(number);
        test.rest(pause);
        test.keys("enter");
        test.unsent(true, slot);
        // It is so until he leaves the card.
        test.slowly("escape enter");
        test.unsent(true, slot);
        // Now he has read it.
        test.keys("enter");
        assert_eq!(test.held(), 1, "{slot}");
    }
}

#[gpui::test]
fn return_behind_a_number_that_came_too_soon_is_read_first(cx: &mut TestAppContext) {
    let (value, stop) = harmful();
    // The recommendation comes just before the number.
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.arrives(3, &stop);
    test.rest(100);
    test.keys("1");
    test.rest(500);
    test.keys("enter");
    test.unsent(true, "advice");
    // The answer is undone, and the other one comes at once.
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.recommend(3, stop.clone());
    test.slowly("enter");
    test.keys("u");
    test.rest(100);
    test.keys("1");
    test.rest(450);
    test.keys("enter");
    test.unsent(true, "undone");
    test.pass();
    test.slowly("1 enter");
    assert_eq!(test.choice_sent(), "allow");
    // A number too soon on the next card takes the one behind Undo with it.
    let slots = [(3, value.clone()), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.recommend(3, stop.clone());
    test.keys("enter");
    for key in ["1", "u", "1"] {
        test.rest(100);
        test.keys(key);
    }
    assert_eq!(test.command(), "rm -rf build");
    test.rest(450);
    test.keys("enter");
    test.unsent(true, "undone at once");
    // A second step that is corrected: to Yes, and to No.
    for (first, then) in [("2", "1"), ("1", "3")] {
        let mut test = connected(cx, "default", &[(3, value.clone())]);
        test.open_with(1);
        test.recommend(3, stop.clone());
        test.keys(first);
        test.rest(100);
        test.keys(then);
        assert!(!test.drawn("answer-deck-confirm"), "{first} {then}");
        test.rest(450);
        test.keys("enter");
        test.unsent(false, "corrected");
        // Escape means that step, and so does not close the deck.
        test.keys("escape");
        assert!(test.read(|this| this.answer_deck_open()));
        test.pass();
        test.slowly(then);
        if then == "1" {
            test.keys("enter");
        }
        let sent = test.choice_sent();
        assert_eq!(sent, if then == "1" { "allow" } else { "stop" });
    }
}

/// The same by finger.
#[gpui::test]
fn a_finger_that_pressed_nothing_is_a_press_as_well(cx: &mut TestAppContext) {
    let (value, stop) = harmful();
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    let at = test.center("answer-deck-choice-1");
    test.finger(Started, at);
    test.arrives(3, &stop);
    test.finger(Ended, at);
    assert!(test.says().is_some());
    test.rest(500);
    test.keys("enter");
    test.unsent(true, "stale");
    let mut test = connected(cx, "default", &[(3, value)]);
    test.open_with(1);
    let second = test.center("answer-deck-choice-1");
    test.click("answer-deck-choice-2");
    test.rest(100);
    assert!(test.drawn("answer-deck-confirm"));
    test.finger(Started, second);
    test.finger(Ended, second);
    assert!(
        !test.drawn("answer-deck-confirm"),
        "the lasting Yes is gone"
    );
}

/// The key that ends the time in which no key counts did nothing either, nor
/// did those before it.
#[gpui::test]
fn return_behind_keys_that_went_nowhere_is_read_first(cx: &mut TestAppContext) {
    for tail in ["1", "o k", ".", "j"] {
        let mut test = night(cx, "13");
        test.keys("y");
        test.rest(2100);
        for (at, key) in tail.split(' ').enumerate() {
            test.keys(key);
            assert!(at > 0 || test.says().is_some(), "{key} was not taken");
            test.rest(200);
        }
        test.rest(300);
        test.keys("enter");
        test.unsent(true, tail);
    }
    let mut test = night(cx, "13");
    test.keys("y");
    test.rest(100);
    test.keys("1 escape");
    test.rest(450);
    test.keys("enter");
    test.unsent(true, "escape");
}

#[gpui::test]
fn a_set_with_a_dropped_digit_is_read_first(cx: &mut TestAppContext) {
    let mut test = night(cx, "08");
    test.keys("2");
    test.rest(100);
    test.keys("2");
    test.rest(450);
    test.keys("enter");
    test.unsent(true, "08");
    test.slowly("escape 2 enter");
    test.unsent(true, "08 again");
    test.keys("enter");
    let sent = test.sent(1);
    let options = |at: usize| sent[0]["answer"]["answers"][at]["options"].clone();
    assert_eq!((options(0), options(1)), (json!([1]), json!([1])));
    // The digits behind Undo: the old answers do not go out again.
    let mut test = connected(cx, "default", &[(3, three())]);
    test.open_with(1);
    test.slowly("1 1 1 enter");
    test.keys("u");
    for digit in ["1", "1", "2"] {
        test.rest(100);
        test.keys(digit);
    }
    test.rest(450);
    test.keys("enter");
    test.unsent(true, "undone");
    // By the button as well.
    test.slowly("escape");
    test.click("answer-deck-submit");
    test.unsent(true, "Send");
}

/// A form of Codex: the digit for the second question is a refusal of the
/// first.
pub(super) fn form_of_codex(asks: &[Value]) -> Value {
    with_card(&set(asks), |card| {
        card["agent"] = "codex".into();
        card["choices"] = json!([
            choice("answer", "Send these answers", "goes_on", "none"),
            choice("decline", "No, carry on without it", "goes_on", "none"),
            choice("cancel", "No, and stop", "stops", "none"),
        ]);
    })
}

#[gpui::test]
fn a_refusal_behind_a_dropped_digit_is_read_first(cx: &mut TestAppContext) {
    let value = form_of_codex(&[
        ask("Dry run?", false, &["Yes", "No"]),
        ask("Where?", false, &["dev", "staging", "canary"]),
    ]);
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.arrives(3, &ticked(&value, 2));
    test.rest(100);
    test.keys("1");
    test.rest(550);
    test.keys("3");
    test.unsent(true, "1 3");
}

/// The link was gone for the number and is back for Return.
#[gpui::test]
fn return_after_the_link_came_back_is_read_first(cx: &mut TestAppContext) {
    let (value, stop) = harmful();
    let mut test = connected(cx, "default", &[(3, value)]);
    test.open_with(1);
    test.recommend(3, stop);
    test.drop_link();
    test.wait("the reading", |this| {
        let front = this.shell.deck.deck.front();
        front.is_some_and(|front| front.standing == Standing::Checking)
    });
    test.pass();
    test.keys("1");
    test.connect_again();
    test.wait("the card", |this| {
        let front = this.shell.deck.deck.front();
        front.is_some_and(|front| {
            front.standing == Standing::Live && front.item.recommendation().is_some()
        })
    });
    test.pass();
    test.keys("enter");
    test.unsent(true, "link");
}

/// What was taken back with Escape is not the suggestion.
#[gpui::test]
fn return_after_escape_sends_nothing(cx: &mut TestAppContext) {
    let mut test = night(cx, "13");
    test.keys("1");
    test.rest(700);
    test.keys("escape");
    test.rest(600);
    test.keys("enter");
    test.unsent(false, "escape");
    assert!(test.read(|this| this.answer_deck_open()));
}

/// Two cards that take one step, with Yes as the suggestion.
pub(super) fn two_plain(cx: &mut TestAppContext) -> Test<'_> {
    let (one, two) = (permission(1, "npm test"), permission(2, "make"));
    let slots = [(3, one.clone()), (4, two.clone())];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.recommend(3, recommend(&one, "allow", "low"));
    test.recommend(4, recommend(&two, "allow", "low"));
    test
}

/// Return right behind a number was its second step. Where there is none it
/// is for nobody: the next card was not read yet.
#[gpui::test]
fn return_behind_a_number_that_took_one_step_is_for_no_card(cx: &mut TestAppContext) {
    let mut test = two_plain(cx);
    test.keys("1");
    let pressed = clock::now();
    test.rest(450);
    test.keys("enter");
    assert_eq!((test.command().as_str(), test.held()), ("make", 1));
    assert!(test.says().is_some_and(|hint| hint.contains("Too soon")));
    for (ms, counts) in [(900, false), (1001, true)] {
        let at = pressed + Duration::from_millis(ms);
        assert_eq!(test.read(|this| this.shell.deck.return_counts(at)), counts);
    }
    // This card lost nothing by it.
    test.rest(1000);
    test.keys("enter");
    assert_eq!(test.standing(), None, "one step");
    // Return behind Return is the way through the night.
    let mut test = two_plain(cx);
    test.keys("enter");
    test.rest(450);
    test.keys("enter");
    assert_eq!(test.held(), 2);
    // And the second step of this very card is one.
    let harmful = permission(2, "rm -rf build");
    let mut test = connected(
        cx,
        "default",
        &[(3, permission(1, "npm test")), (4, harmful)],
    );
    test.open_with(2);
    test.keys("1");
    test.reads();
    test.keys("1");
    test.rest(450);
    test.keys("enter");
    assert_eq!(test.held(), 2);
}

/// A set that was begun and left: he is still not on every question.
#[gpui::test]
fn a_set_that_was_left_is_still_begun(cx: &mut TestAppContext) {
    for way in ["right left", "cmd-j cmd-j", "undo"] {
        for (keys, sent) in [
            ("enter enter", [1, 0, 0]),
            // From the first question again.
            ("2 2 2 enter", [1, 1, 1]),
        ] {
            let value = three();
            let slots = [(3, permission(1, "make")), (4, value.clone())];
            let mut test = connected(cx, "default", &slots);
            test.terminal("");
            test.open_with(2);
            test.resize(1194., 834.);
            test.recommend(4, ticked(&value, 3));
            if test.command() != "make" {
                test.slowly("right");
            }
            if way == "undo" {
                // The card before is answered again.
                test.keys("1");
                test.reads();
                test.slowly("2");
                test.keys("u");
                test.pass();
                test.slowly("3");
                test.reads();
            } else {
                test.slowly("right 2");
                test.slowly(way);
            }
            if test.command() == "make" {
                test.slowly("right");
            }
            assert!(test.read(|this| this.answer_deck_open()));
            assert_eq!((test.command(), test.active()), (String::new(), 0));
            let before = test.held();
            let (others, last) = keys.rsplit_once(' ').unwrap_or_default();
            for key in others.split(' ') {
                test.slowly(key);
                assert!(test.command().is_empty(), "{way}: {key} sent it");
            }
            assert_eq!(
                test.ticks(),
                sent.map(|option| vec![option]),
                "{way} {keys}"
            );
            test.keys(last);
            assert!(test.held() > before || test.command() == "make", "{way}");
        }
    }
    // Sent and undone, the whole set goes out with one Return again.
    let value = three();
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.recommend(3, ticked(&value, 3));
    test.slowly("2");
    test.click("answer-deck-submit");
    assert_eq!(test.held(), 1);
    test.slowly("u enter");
    assert_eq!(test.held(), 1);
}

/// The digit that means this answer takes Claude's tick away.
#[gpui::test]
fn a_digit_that_takes_claudes_tick_away_is_read_first(cx: &mut TestAppContext) {
    let mut test = night(cx, "16");
    assert_eq!(test.ticks(), [[2, 3]]);
    test.slowly("3 enter");
    test.unsent(true, "3");
    test.keys("enter");
    let sent = test.sent(1);
    assert_eq!(sent[0]["answer"]["answers"][0]["options"], json!([3]));
    // One more tick is one step, and so is what a finger does to a box.
    let mut test = night(cx, "16");
    test.slowly("1 enter");
    assert_eq!(test.held(), 1);
    let mut test = night(cx, "16");
    test.click("answer-deck-choice-3");
    test.pass();
    test.keys("enter");
    assert_eq!(test.held(), 1);
}

/// The last question of a form of Codex is on the screen.
fn at_the_last<'a>(cx: &'a mut TestAppContext, asks: &[Value]) -> Test<'a> {
    let mut test = connected(cx, "default", &[(3, form_of_codex(asks))]);
    test.open_with(1);
    if asks.len() > 1 {
        test.slowly("2");
    }
    test
}

/// A question that wants text: its first sign refuses nothing.
#[gpui::test]
fn the_first_digit_of_a_text_is_no_refusal(cx: &mut TestAppContext) {
    let version = ask("Which version?", false, &[]);
    for asks in [
        vec![version.clone()],
        vec![ask("Where?", false, &["dev", "staging"]), version],
    ] {
        let mut test = at_the_last(cx, &asks);
        test.paced("1 . 4", 150);
        test.unsent(false, "1.4");
        assert!(
            test.says()
                .is_some_and(|hint| hint.contains("goes nowhere"))
        );
        // Its button is still there.
        let mut test = at_the_last(cx, &asks);
        test.click("answer-deck-choice-0");
        assert_eq!(test.held(), 1);
        assert_eq!(test.choice_sent(), "decline");
    }
}

/// A button that is no answer, and the screen changed under the finger.
#[gpui::test]
fn a_button_that_changed_under_the_finger_says_so(cx: &mut TestAppContext) {
    let one = permission(1, "npm test");
    for name in [
        "answer-deck-reply",
        "answer-deck-undo",
        "answer-deck-later",
        "answer-deck-terminal",
    ] {
        let (ls, make) = (permission(5, "ls"), permission(6, "make"));
        let slots = [(2, ls), (3, one.clone()), (4, make)];
        let mut test = connected(cx, "default", &slots);
        test.open_with(3);
        test.keys("1");
        test.pass();
        assert_eq!(test.command(), "ls");
        let at = test.center(name);
        test.finger(Started, at);
        test.arrives(2, &recommend(&permission(5, "ls"), "allow", "low"));
        test.finger(Ended, at);
        assert_eq!(
            (test.command().as_str(), test.typing()),
            ("ls", false),
            "{name}"
        );
        let hint = test.says().unwrap_or_default();
        assert!(hint.contains("Too soon"), "{name}: {hint}");
        // It was no press for an answer. Return counts a second after the 1.
        test.rest(1000);
        test.keys("enter");
        assert_eq!(test.command(), "make", "{name}: one step");
    }
    // The space between the buttons is none of them.
    let mut test = connected(cx, "default", &[(3, one.clone())]);
    test.open_with(1);
    let first = test.cx.debug_bounds("answer-deck-choice-1");
    let first = first.unwrap_or_else(|| panic!("no choice"));
    let at = gpui::point(first.center().x, first.bottom() + px(3.));
    test.finger(Started, at);
    test.arrives(3, &recommend(&one, "allow", "low"));
    test.finger(Ended, at);
    assert_eq!(test.says(), None);
}

/// The recorded night with its suggestions, by Return and by finger: how
/// many presses it takes when none goes wrong.
#[gpui::test]
fn the_recorded_night_takes_no_press_more(cx: &mut TestAppContext) {
    let cards = slots();
    for touch in [false, true] {
        let pairs = cards.iter().map(pair).collect::<Vec<_>>();
        let open = (1..).zip(pairs.iter().map(|(value, _)| value.clone()));
        let mut test = connected(cx, "default", &open.collect::<Vec<_>>());
        for (slot, (_, made)) in (1..).zip(&pairs) {
            let name = crate::ask::recommendation_name(slot);
            test.host.doc().set_named(&name, made.clone());
        }
        test.open();
        test.resize(1194., 834.);
        test.wait("the night", |this| {
            let mut items = this.shell.deck.deck.items();
            this.answer_deck_waiting() == cards.len()
                && items.all(|item| item.recommendation().is_some())
        });
        test.pass();
        let (mut presses, mut most) = (0, 0);
        while test.standing().is_some() {
            let way = test.read(|this| {
                let item = this.shell.deck.deck.current()?;
                let (card, made) = (item.card()?, item.recommendation()?);
                let numbers = crate::ask::deck::press::numbered(card, 0);
                let said = |press: &Press| match press {
                    Press::Choice(key) => *key == made.choice,
                    Press::Option { option, .. } => {
                        let first = made.answers.first();
                        first.is_some_and(|given| given.options.first() == Some(option))
                    }
                    _ => false,
                };
                numbers
                    .iter()
                    .find(|one| said(&one.press))
                    .map(|one| one.number)
            });
            let number = way.unwrap_or_else(|| panic!("no button"));
            let front = |this: &Smoke| this.shell.deck.deck.current().map(|item| item.key.clone());
            let (before, mut steps) = (test.read(front), 0);
            while test.read(front) == before {
                steps += 1;
                assert!(steps < 5, "{number}");
                let armed = test.drawn("answer-deck-confirm");
                if touch {
                    let choice = format!("answer-deck-choice-{number}");
                    let set = test.drawn("answer-deck-submit");
                    test.click(match (armed, set) {
                        (true, _) => "answer-deck-confirm",
                        (_, true) => "answer-deck-submit",
                        _ => Box::leak(choice.into_boxed_str()),
                    });
                } else if steps == 2 && !armed {
                    test.keys(&number.to_string());
                } else {
                    test.keys("enter");
                }
                test.pass();
            }
            if touch {
                test.reads();
            }
            presses += steps;
            most = most.max(steps);
        }
        println!("night by finger {touch}: {presses} presses, at most {most} a card");
        assert_eq!((presses, most), (cards.len(), 1), "touch {touch}");
    }
}

/// Keys while the deck gives way to a terminal are for that terminal. He
/// takes the opening back, and Return is not what those keys meant.
#[gpui::test]
fn return_after_an_opening_was_called_off_is_read_first(cx: &mut TestAppContext) {
    let value = with_card(&permission(1, "make"), |card| {
        card["session"] = "space-9".into();
    });
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.recommend(3, recommend(&value, "stop", "low"));
    let (backend, _wire) = test.host.recorded(false).unwrap_or_else(|e| panic!("{e}"));
    test.view.update(test.cx, |this, _| {
        this.terminal.core_test_backend = Some(backend);
    });
    test.keys("cmd-o 1 escape");
    assert!(test.read(|this| this.answer_deck_open()));
    test.pass();
    test.keys("enter");
    test.unsent(true, "opening");
}
