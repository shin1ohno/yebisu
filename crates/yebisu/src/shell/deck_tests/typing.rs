//! The text field and the keys: words are never lost, never sent by
//! accident, and never read as presses.
use super::*;
use gpui::EntityInputHandler as _;

fn two(cx: &mut TestAppContext) -> Test<'_> {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test
}

impl Test<'_> {
    fn compose(&mut self, text: &str) {
        let field = self.read(|this| this.shell.deck.visit.as_ref().map(|v| v.field.clone()));
        let field = field.unwrap_or_else(|| panic!("closed"));
        self.cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
        self.cx.run_until_parked();
    }
}

/// Command Z while writing would take the last answer back and turn the
/// rest of the sentence into presses on its card.
#[gpui::test]
fn command_z_in_the_field_takes_no_answer_back(cx: &mut TestAppContext) {
    let mut test = two(cx);
    test.keys("1");
    test.pass();
    test.keys("r");
    test.cx.simulate_input("use version ");
    test.keys("cmd-z");
    assert!(test.types());
    assert_eq!(test.command(), "make");
    test.cx.simulate_input("3");
    test.cx.run_until_parked();
    assert_eq!(test.field(), "use version 3");
    assert_eq!(test.sent(1)[0]["answer"], json!({"choice": "allow"}));
    // On the card it does.
    test.keys("escape 1");
    assert_eq!(test.held(), 0, "the words wait");
}

/// Something above the deck gives the keys back to the terminal, or to
/// nobody: the open field gets them again, and no key is a press.
#[gpui::test]
fn a_field_that_is_open_has_the_keys(cx: &mut TestAppContext) {
    let mut test = two(cx);
    test.keys("r");
    test.cx.simulate_input("v");
    let view = test.view.clone();
    for on_card in [false, true] {
        test.cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let visit = this.shell.deck.visit.as_ref();
                let card = visit.map(|visit| visit.focus.clone());
                let focus = card.filter(|_| on_card);
                focus
                    .unwrap_or_else(|| this.terminal_focus.clone())
                    .focus(window, cx);
                cx.notify();
            });
        });
        test.cx.run_until_parked();
        assert!(test.types(), "{on_card}");
        test.cx.simulate_input("3");
        test.cx.run_until_parked();
        assert_eq!(test.held(), 0);
    }
    assert_eq!(test.field(), "v33");
    assert!(test.wire.try_recv().is_err());
}

#[gpui::test]
fn return_and_send_do_not_go_past_words(cx: &mut TestAppContext) {
    let value = permission(1, "npm test");
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.recommend(3, recommend(&value, "allow", "low"));
    test.keys("r");
    test.cx.simulate_input("no, lint first");
    test.slowly("escape enter");
    assert_eq!(test.held(), 0);
    assert!(test.drawn("answer-deck-hint"), "it says why");
    test.click("answer-deck-choice-1");
    assert_eq!(test.held(), 0);
    test.keys("r");
    assert_eq!(test.field(), "no, lint first");
    test.pass();
    test.keys("cmd-enter");
    let want = json!({"choice": "tell", "text": "no, lint first"});
    assert_eq!(test.sent(1)[0]["answer"], want);
}

/// A tick in a set does not delete what was written for it.
#[gpui::test]
fn a_tick_leaves_the_words_alone(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, form(1, 2))]);
    test.open_with(1);
    test.keys("r");
    test.cx.simulate_input("MariaDB");
    test.slowly("escape 2");
    assert_eq!(test.read(|this| this.shell.deck.deck.draft().active), 0);
    assert!(test.drawn("answer-deck-confirm-row"));
    test.slowly("r");
    assert_eq!(test.field(), "MariaDB");
    test.keys("cmd-enter");
    test.pass();
    test.keys("1 enter");
    let given = test.sent(1)[0]["answer"]["answers"].clone();
    let want = json!([{"options": [], "text": "MariaDB"}, {"options": [0], "text": ""}]);
    assert_eq!(given, want);
}

/// "Choices" is touched in the middle of a Japanese word.
#[gpui::test]
fn leaving_the_field_ends_a_composition(cx: &mut TestAppContext) {
    let mut test = two(cx);
    test.keys("r");
    test.compose("さきに");
    test.pass();
    test.click("answer-deck-send-text");
    assert_eq!((test.held(), test.typing()), (0, true));
    assert!(test.drawn("answer-deck-hint"), "it says why");
    test.click("answer-deck-leave-field");
    assert!(!test.typing());
    test.pass();
    test.click("answer-deck-choice-3");
    assert_eq!(test.held(), 0, "the word waits");
    assert!(test.drawn("answer-deck-hint"));
    test.keys("right");
    assert_eq!(test.command(), "make", "the keys work");
    test.pass();
    test.keys("left");
    test.pass();
    test.keys("r");
    assert_eq!(test.field(), "さきに");
    test.keys("escape cmd-j");
    assert!(!test.read(|this| this.answer_deck_open()));
}

/// The question ends while the owner writes: the screen says so where Send
/// was, and the words stay in sight.
#[gpui::test]
fn a_question_that_ends_while_writing_says_so(cx: &mut TestAppContext) {
    let mut test = two(cx);
    test.keys("r");
    test.cx.simulate_input("lint first");
    test.slot(3, settled(1, "superseded", None));
    test.wait("the end", |this| {
        let front = this.shell.deck.deck.front();
        front.is_some_and(|front| front.standing != Standing::Live)
    });
    test.pass();
    assert!(!test.drawn("answer-deck-send-text"));
    assert!(test.drawn("answer-deck-confirm-row"));
    assert!(test.drawn("answer-deck-field"));
    test.keys("cmd-enter");
    assert_eq!(test.held(), 0);
    test.click("answer-deck-next");
    assert_eq!(test.command(), "make");
    assert_eq!(test.field(), "");
    test.pass();
    test.keys("3");
    assert_eq!(test.sent(1)[0]["id"], permission(2, "make")["id"]);
}

/// A suggested reply is sent by one press only where all of it stands on
/// the card.
#[gpui::test]
fn suggested_words_are_read_before_they_are_sent(cx: &mut TestAppContext) {
    let value = permission(1, "npm test");
    let mut made = recommend(&value, "tell", "low");
    made["text"] = "Run the linter first.".into();
    let mut test = connected(cx, "default", &[(3, value)]);
    test.open_with(1);
    test.cx.simulate_resize(size(px(1366.), px(1024.)));
    test.recommend(3, made.clone());
    assert!(test.drawn("answer-deck-drafted"));
    // The window becomes too narrow for it.
    test.cx.simulate_resize(size(px(375.), px(700.)));
    test.pass();
    assert!(!test.drawn("answer-deck-drafted"));
    // Return spells it out first, and the button opens the field with it.
    test.slowly("enter");
    assert!(test.spelled());
    assert_eq!((test.held(), test.typing()), (0, false));
    test.slowly("escape 4");
    assert!(!test.spelled());
    assert_eq!((test.held(), test.typing()), (0, true));
    assert_eq!(test.field(), "Run the linter first.");
    test.keys("escape");
    // Wide again, but it is cut off at the edge of its box, which is low in a
    // low window.
    test.resize(1366., 680.);
    made["text"] = ["Run the linter first, then again."; 7].join(" ").into();
    test.recommend(3, made.clone());
    test.slowly("enter");
    assert!(test.spelled());
    assert_eq!((test.held(), test.typing()), (0, false));
    test.keys("escape");
    // Characters nobody sees are not words that were on the screen.
    made["text"] = "Run the linter first.\u{1bca0}\u{1bca1}".into();
    test.recommend(3, made.clone());
    test.slowly("enter");
    assert!(test.spelled());
    test.keys("escape");
    made["text"] = "Run the linter first.".into();
    test.recommend(3, made);
    test.keys("enter");
    let want = json!({"choice": "tell", "text": "Run the linter first."});
    assert_eq!(test.sent(1)[0]["answer"], want);
}

/// The app goes away without time to send: the answer that was held comes
/// back, and the card the owner writes on stays, with every word.
#[cfg(not(target_os = "ios"))]
#[gpui::test]
fn words_outlive_an_app_that_goes_away(cx: &mut TestAppContext) {
    use crate::grace::seams;
    use gpui::AppLifecyclePhase::{Active, Background, Inactive};
    let mut test = two(cx);
    test.view
        .update(test.cx, |this, _| this.grace.begin = seams::refused);
    test.slowly("1 r");
    test.cx.simulate_input("  lint first");
    assert_eq!((test.command().as_str(), test.held()), ("make", 1));
    for phase in [Inactive, Background, Active] {
        test.view
            .update(test.cx, |this, cx| this.lifecycle(phase, cx));
        test.cx.run_until_parked();
    }
    assert_eq!(test.held(), 0);
    assert_eq!(test.command(), "make");
    assert!(test.typing());
    assert_eq!(test.field(), "  lint first");
    assert_eq!(test.written(), Vec::<Value>::new());
}

/// A tap into the field that is still empty, by finger and by trackpad. The
/// answer given just before goes out, and the words that follow are there.
#[gpui::test]
fn a_tap_into_the_empty_field_is_only_a_tap(cx: &mut TestAppContext) {
    for finger in [true, false] {
        let mut test = two(cx);
        test.keys("1");
        test.rest(600);
        test.keys("r");
        assert!(test.types());
        let at = test.center("answer-deck-field");
        if finger {
            test.finger(gpui::TouchPhase::Started, at);
            test.finger(gpui::TouchPhase::Ended, at);
        } else {
            test.cx.simulate_click(at, Modifiers::none());
        }
        test.cx.simulate_input("lint first");
        assert_eq!(test.field(), "lint first");
        assert_eq!(test.sent(1)[0]["answer"]["choice"], "allow", "{finger}");
    }
}
