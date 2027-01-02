//! The moment after an answer: the next card is there, and nobody read it.
use super::{lost::*, sets::*, *};
use gpui::TouchPhase::{Cancelled, Ended, Moved, Started};

const ONE: &str = "answer-deck-choice-1";
const NO: &str = "answer-deck-choice-3";

impl Test<'_> {
    /// A key, or a tap on the button of that name.
    fn press(&mut self, press: &'static str) {
        if press.starts_with("answer-deck") {
            self.click(press);
        } else {
            self.keys(press);
        }
    }

    /// Still on `command` with `held` answers, and the deck says why.
    fn refused(&mut self, command: &str, held: usize, hint: &str, case: &str) {
        assert_eq!(
            (self.command().as_str(), self.held()),
            (command, held),
            "{case}"
        );
        let said = self.says().unwrap_or_default();
        assert!(said.contains(hint), "{case}: {said}");
    }
}

/// Whatever gave the answer, by key or by finger.
#[gpui::test]
fn a_number_or_a_tap_behind_an_answer_is_for_no_card(cx: &mut TestAppContext) {
    for first in ["1", ONE, "enter"] {
        for second in ["1", "3", ONE, NO] {
            let case = format!("{first} {second}");
            let mut test = two_plain(cx);
            test.press(first);
            assert_eq!(
                (test.command().as_str(), test.held()),
                ("make", 1),
                "{case}"
            );
            test.rest(450);
            test.press(second);
            test.refused("make", 1, "Too soon", &case);
            // That one begins the second again.
            test.rest(900);
            test.press(second);
            test.refused("make", 1, "Too soon", &case);
            // Now he has had a second for it, and the press is a press.
            test.rest(1001);
            test.press(second);
            assert_eq!(test.command(), "", "{case}");
        }
    }
    // So does a number that no button has, and one in the first moment.
    for number in ["9", "3"] {
        let mut test = two_plain(cx);
        test.keys("1");
        for _ in 0..3 {
            test.rest(350);
            test.keys(number);
        }
        test.rest(450);
        test.keys("3");
        test.refused("make", 1, "Too soon", number);
    }
    // What was pressed was meant for something (6.2a).
    let mut test = two_plain(cx);
    test.keys("1");
    test.rest(450);
    test.keys("3");
    test.rest(1001);
    test.keys("enter");
    assert_eq!((test.command().as_str(), test.spelled()), ("make", true));
}

/// The refusal of a form has a key of its own, which is no number.
#[gpui::test]
fn the_key_for_cancel_behind_an_answer_is_for_no_form(cx: &mut TestAppContext) {
    let form = form_of_codex(&[ask("Dry run?", false, &["Yes", "No"])]);
    let slots = [(3, permission(1, "make")), (4, form)];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    if test.command() != "make" {
        test.slowly("right");
    }
    test.keys("1");
    test.rest(450);
    test.keys("x");
    assert!(test.standing().is_some());
    test.refused("", 1, "Too soon", "x");
    // It was lost, so the refusal is read before it goes.
    test.rest(1001);
    test.slowly("x");
    assert!(test.spelled());
    test.keys("enter");
    assert_eq!(test.standing(), None);
}

/// Return was the second step of the tap, or of the button that sends a set.
#[gpui::test]
fn return_behind_a_tap_is_for_no_card(cx: &mut TestAppContext) {
    for pause in [450, 900] {
        let mut test = two_plain(cx);
        test.click(ONE);
        test.rest(pause);
        test.keys("enter");
        test.refused("make", 1, "Too soon", "tap");
        // This card lost nothing by it.
        test.rest(1001);
        test.keys("enter");
        assert_eq!(test.command(), "");
    }
    let (value, next) = (three(), permission(9, "make"));
    let mut test = connected(cx, "default", &[(3, value.clone()), (4, next.clone())]);
    test.open_with(2);
    test.recommend(3, ticked(&value, 3));
    test.recommend(4, recommend(&next, "allow", "low"));
    if test.command() == "make" {
        test.slowly("right");
    }
    test.click("answer-deck-submit");
    test.rest(450);
    test.keys("enter");
    test.refused("make", 1, "Too soon", "Send");
}

/// A second step that stands on this card is for it, by key and by finger.
#[gpui::test]
fn the_second_step_counts_within_the_second(cx: &mut TestAppContext) {
    for confirm in ["enter", "answer-deck-confirm"] {
        let mut test = two_plain(cx);
        test.keys("enter");
        test.rest(450);
        test.keys("3");
        test.rest(410);
        test.keys("enter");
        assert!(test.spelled());
        test.rest(410);
        test.press(confirm);
        assert_eq!(
            (test.command(), test.held()),
            (String::new(), 2),
            "{confirm}"
        );
    }
}

/// An Undo in time ends the second: the card is the one he had read.
#[gpui::test]
fn a_number_behind_undo_is_for_the_card_that_is_back(cx: &mut TestAppContext) {
    for plan in [&["u"][..], &["3", "u"], &["cmd-z"], &["answer-deck-undo"]] {
        let mut test = two_plain(cx);
        test.keys("1");
        for press in plan {
            test.rest(450);
            test.press(press);
        }
        assert_eq!(test.command(), "npm test", "{plan:?}");
        test.rest(450);
        test.keys("3");
        assert_eq!((test.command().as_str(), test.held()), ("make", 1));
        assert_eq!(test.sent(1)[0]["answer"]["choice"], "stop", "{plan:?}");
    }
}

/// An Undo that comes too late says so, and the No behind it is not for the
/// card that is there instead.
#[gpui::test]
fn what_follows_an_undo_that_came_too_late_is_for_no_card(cx: &mut TestAppContext) {
    for undo in ["cmd-z", "u"] {
        for (pause, no) in [(200, "3"), (800, "3"), (450, NO), (900, NO)] {
            let case = format!("{undo} {pause} {no}");
            let mut test = two_plain(cx);
            test.keys("1");
            test.rest(2600);
            test.keys(undo);
            test.refused("make", 0, "Too late", &case);
            test.rest(pause);
            test.press(no);
            assert_eq!(
                (test.command().as_str(), test.held()),
                ("make", 0),
                "{case}"
            );
            assert!(test.says().is_some(), "{case}");
        }
    }
    // Before any answer there is nothing that could be late.
    let mut test = two_plain(cx);
    test.keys("u");
    test.refused("npm test", 0, "goes nowhere", "u");
}

/// A finger that went down on Undo in time takes the answer back.
#[gpui::test]
fn a_finger_on_undo_keeps_the_answer_back(cx: &mut TestAppContext) {
    for (down, up) in [(1700, 100), (1900, 200), (1990, 800)] {
        let mut test = two_plain(cx);
        test.keys("1");
        test.rest(down);
        let at = test.center("answer-deck-undo");
        test.finger(Started, at);
        test.rest(up);
        test.finger(Ended, at);
        assert_eq!(
            (test.command().as_str(), test.held()),
            ("npm test", 0),
            "{down}"
        );
        test.rest(450);
        test.keys("3");
        assert_eq!(test.sent(1)[0]["answer"]["choice"], "stop", "{down} {up}");
    }
    // An older answer that goes out meanwhile is not the one he means.
    let mut test = two_plain(cx);
    test.keys("enter");
    test.rest(900);
    test.keys("enter");
    test.rest(1000);
    let at = test.center("answer-deck-undo");
    test.finger(Started, at);
    test.rest(1700);
    assert_eq!(test.held(), 1, "the first went out");
    test.finger(Ended, at);
    assert_eq!((test.command().as_str(), test.held()), ("make", 0));
    // Not for ever, and then it says so.
    let mut test = two_plain(cx);
    test.keys("1");
    test.rest(1900);
    let at = test.center("answer-deck-undo");
    test.finger(Started, at);
    test.rest(1700);
    test.refused("make", 0, "Too late", "held");
    test.finger(Ended, at);
    test.rest(450);
    test.keys("3");
    assert_eq!((test.command().as_str(), test.held()), ("make", 0));
}

/// A tap that slid away, or that the system took, answered nothing: Return
/// behind it is not the suggestion, and no other second step.
#[gpui::test]
fn return_behind_a_tap_that_slid_away_is_read_first(cx: &mut TestAppContext) {
    let (value, stop) = harmful();
    for (slid, end, counts) in [
        (20., Ended, true),
        (26., Ended, false),
        (60., Ended, false),
        (0., Cancelled, false),
    ] {
        for armed in [false, true] {
            let case = format!("{slid} {end:?} {armed}");
            let mut test = connected(cx, "default", &[(3, value.clone())]);
            test.open_with(1);
            test.recommend(3, stop.clone());
            if armed {
                // The lasting Yes, which he corrects.
                test.slowly("2");
            }
            let at = test.center(ONE);
            let there = at + gpui::point(px(slid), px(0.));
            test.touch(Started, at);
            test.slide(Moved, at, there);
            test.slide(end, at, there);
            assert_eq!(test.says().is_some(), !counts, "{case}");
            test.rest(500);
            test.keys("enter");
            if counts {
                assert_eq!(test.choice_sent(), "allow", "{case}");
            } else {
                test.unsent(!armed, &case);
            }
        }
    }
}

/// A question with several answers that is there again after Undo: the same
/// digits take his ticks away, or go beside his words.
#[gpui::test]
fn digits_that_meet_an_answer_of_before_are_read_first(cx: &mut TestAppContext) {
    let flows = ["coupon", "sold out", "network", "english"];
    let value = set(&[ask("Which flows?", true, &flows)]);
    let start = |keys: &str, cx: &mut TestAppContext| -> (Vec<Vec<usize>>, bool, usize) {
        let mut test = connected(cx, "default", &[(3, value.clone())]);
        test.open_with(1);
        for key in keys.split(' ') {
            test.rest(450);
            test.keys(key);
        }
        (test.ticks(), test.spelled(), test.held())
    };
    let met = start("1 2 3 enter u 1 2 enter", cx);
    assert_eq!(met, (vec![vec![2]], true, 0));
    // So do ticks of a card that he left.
    let mut test = connected(
        cx,
        "default",
        &[(3, value.clone()), (4, permission(9, "make"))],
    );
    test.open_with(2);
    if test.command() == "make" {
        test.slowly("right");
    }
    test.slowly("1 2 right left 1 enter");
    assert_eq!((test.spelled(), test.held()), (true, 0));
    // One more beside his ticks is one step, and so is one he set just now.
    assert_eq!(start("1 2 enter u 3 enter", cx).2, 1);
    assert_eq!(start("1 2 2 enter", cx).2, 1);
    // His words of before, and a tick beside them.
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.slowly("r");
    test.cx.simulate_input("none of them");
    test.keys("cmd-enter");
    test.pass();
    test.slowly("enter");
    assert_eq!(test.held(), 1);
    test.slowly("u 4 enter");
    assert_eq!((test.spelled(), test.held()), (true, 0));
}
