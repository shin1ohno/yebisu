//! Sets of questions: every answer goes to the question it was meant for.
use super::*;
use gpui::TouchPhase::{Ended, Started};

pub(super) fn ask(question: &str, multi: bool, labels: &[&str]) -> Value {
    let options = labels
        .iter()
        .map(|label| json!({"label": label, "description": "", "preview": ""}));
    json!({"question": question, "header": "", "multi": multi, "own_words": true,
        "options": options.collect::<Vec<_>>()})
}

pub(super) fn choice(key: &str, label: &str, then: &str, text: &str) -> Value {
    json!({"key": key, "n": null, "label": label, "then": then, "style": "default",
        "grants": [], "text": text})
}

/// A form as the helper makes it for Claude Code.
pub(super) fn set(asks: &[Value]) -> Value {
    with_card(&form(1, 1), |card| {
        card["question"]["asks"] = asks.to_vec().into();
        card["choices"] = json!([
            choice("answer", "Send these answers", "goes_on", "none"),
            choice("stop", "No", "stops", "none"),
            choice(
                "tell",
                "No, and say what to do instead",
                "goes_on",
                "required"
            ),
            choice("release", "Answer in the terminal", "goes_on", "none"),
        ]);
    })
}

pub(super) fn three() -> Value {
    set(&[
        ask("Keep the old table?", false, &["Yes", "No"]),
        ask("Run the tests?", false, &["Yes", "No"]),
        ask("Delete the backups?", false, &["Yes", "No"]),
    ])
}

/// Claude ticks the first option of every question.
pub(super) fn ticked(value: &Value, asks: usize) -> Value {
    let mut made = recommend(value, "answer", "low");
    made["answers"] = vec![json!({"options": [0], "text": ""}); asks].into();
    made
}

impl Test<'_> {
    pub(super) fn ticks(&mut self) -> Vec<Vec<usize>> {
        self.read(|this| {
            let answers = this.shell.deck.deck.draft().answers();
            answers.into_iter().map(|given| given.options).collect()
        })
    }

    pub(super) fn active(&mut self) -> usize {
        self.read(|this| this.shell.deck.deck.draft().active)
    }

    pub(super) fn says(&mut self) -> Option<String> {
        self.read(|this| {
            let visit = this.shell.deck.visit.as_ref();
            visit.and_then(|visit| visit.hint.clone())
        })
    }

    pub(super) fn paced(&mut self, keys: &str, ms: u64) {
        for key in keys.split(' ') {
            self.keys(key);
            std::thread::sleep(Duration::from_millis(ms));
            self.cx.run_until_parked();
        }
    }
}

/// The same presses mean the same, whether Claude ticked the set or not.
#[gpui::test]
fn every_press_goes_to_the_next_question(cx: &mut TestAppContext) {
    for suggested in [false, true] {
        for touch in [false, true] {
            let value = three();
            let mut test = connected(cx, "default", &[(3, value.clone())]);
            test.open_with(1);
            test.resize(1194., 834.);
            if suggested {
                test.recommend(3, ticked(&value, 3));
            }
            for (at, number) in [2, 1, 2].into_iter().enumerate() {
                assert_eq!(test.active(), at);
                if touch {
                    let name = ["answer-deck-choice-1", "answer-deck-choice-2"][number - 1];
                    let at = test.center(name);
                    test.finger(Started, at);
                    test.finger(Ended, at);
                } else {
                    test.keys(&number.to_string());
                }
                test.pass();
            }
            let case = format!("suggested {suggested} touch {touch}");
            assert_eq!(test.ticks(), [[1], [0], [1]], "{case}");
            test.keys("enter");
            assert_eq!(test.held(), 1, "{case}");
            // Given again after Undo, they go the same way.
            test.slowly("u 1 2 1");
            assert_eq!(test.ticks(), [[0], [1], [0]], "{case}");
        }
    }
}

/// Return takes what stands there: all of it while the owner changed
/// nothing, and question by question once he began to answer.
#[gpui::test]
fn return_sends_no_tick_of_a_question_he_was_not_on(cx: &mut TestAppContext) {
    let value = set(&[
        ask("Which tests?", true, &["unit", "e2e", "load"]),
        ask("Keep the old table?", false, &["Yes", "No"]),
        ask("Delete the backups?", false, &["Yes", "No"]),
    ]);
    let start = |cx: &mut TestAppContext, keys: &str| {
        let mut test = connected(cx, "default", &[(3, value.clone())]);
        test.open_with(1);
        test.recommend(3, ticked(&value, 3));
        let mut seen = Vec::new();
        for key in keys.split(' ') {
            test.slowly(key);
            seen.push((test.active(), test.held()));
        }
        seen
    };
    assert_eq!(start(cx, "enter"), [(0, 1)]);
    let walked = start(cx, "2 enter enter enter");
    assert_eq!(walked, [(0, 0), (1, 0), (2, 0), (0, 1)]);
}

/// An MCP form of Codex: the second digit is the second question's, not a
/// refusal of the first.
#[gpui::test]
fn a_digit_of_the_second_question_is_no_refusal(cx: &mut TestAppContext) {
    let value = with_card(
        &set(&[
            ask("Dry run?", false, &["Yes", "No"]),
            ask("Where?", false, &["dev", "staging", "canary", "production"]),
        ]),
        |card| {
            card["agent"] = "codex".into();
            card["choices"] = json!([
                choice("answer", "Send these answers", "goes_on", "none"),
                choice("decline", "No, carry on without it", "goes_on", "none"),
                choice("cancel", "No, and stop", "stops", "none"),
            ]);
        },
    );
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.recommend(3, ticked(&value, 2));
    test.slowly("1 3");
    assert_eq!((test.ticks(), test.held()), (vec![vec![0], vec![2]], 0));
}

/// Digits at typing speed: one that comes before its question was there is
/// dropped, and so are those behind it, and the deck says so.
#[gpui::test]
fn a_dropped_digit_takes_the_next_ones_with_it(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, three())]);
    test.open_with(1);
    test.keys("1");
    assert_eq!(test.active(), 1);
    for key in ["2", "1", "1"] {
        std::thread::sleep(Duration::from_millis(150));
        test.cx.run_until_parked();
        test.keys(key);
        assert!(test.says().is_some_and(|hint| hint.contains("Too soon")));
    }
    assert_eq!((test.ticks()[0].clone(), test.active()), (vec![0], 1));
    test.pass();
    test.slowly("2 1");
    assert_eq!(test.ticks(), [[0], [1], [0]]);
    // It is said for a moment only.
    test.keys("2");
    test.wait("quiet", |this| {
        let visit = this.shell.deck.visit.as_ref();
        visit.is_some_and(|visit| visit.hint.is_none())
    });
}

/// Send, its second step taken back, and a tick changed: Return still means
/// the ticks.
#[gpui::test]
fn return_lives_after_send_was_taken_back(cx: &mut TestAppContext) {
    let long = [
        "Keep the present middleware and only add the new header check",
        "Replace the middleware with the one of the framework itself",
    ];
    let value = set(&[
        ask("Which middleware?", false, &long),
        ask(
            "Which tests?",
            true,
            &["unit tests of the whole service", "end to end tests"],
        ),
    ]);
    let mut test = connected(cx, "default", &[(3, value)]);
    test.open_with(1);
    test.slowly("1 1");
    test.click("answer-deck-submit");
    test.pass();
    assert!(test.spelled());
    test.slowly("escape 2 enter");
    assert!(test.spelled());
    test.keys("space");
    test.pass();
    test.keys("enter");
    assert_eq!(test.held(), 1);
}

/// A number that opens the field on one card does not send Claude's words
/// on the next, and what is typed where no field is open presses nothing.
#[gpui::test]
fn a_number_for_words_always_opens_the_field(cx: &mut TestAppContext) {
    let slots = [
        (3, permission(1, "npm run lint")),
        (4, permission(2, "make")),
    ];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.resize(1194., 834.);
    let mut made = recommend(&slots[0].1, "tell", "low");
    made["text"] = "Run the linter first.".into();
    test.recommend(3, made);
    test.recommend(4, recommend(&slots[1].1, "allow", "low"));
    test.slowly("4");
    assert_eq!((test.held(), test.typing()), (0, true));
    assert_eq!(test.field(), "Run the linter first.");
    test.slowly("escape");
    // By finger and by Return it goes out as it stands on the card.
    test.click("answer-deck-choice-4");
    assert_eq!((test.command().as_str(), test.held()), ("make", 1));
    test.pass();
    // The owner writes on, and no field is open.
    test.paced("o n l y space 1 space r e p l i c a enter", 110);
    assert_eq!((test.command().as_str(), test.held()), ("make", 1));
    assert!(
        test.says()
            .is_some_and(|hint| hint.contains("goes nowhere"))
    );
    // He stops to think, and ends his sentence with Return.
    std::thread::sleep(Duration::from_millis(2100));
    test.cx.run_until_parked();
    assert!(test.says().is_some(), "it is still so");
    test.slowly("enter");
    assert_eq!((test.command().as_str(), test.held()), ("make", 1));
    assert!(test.says().is_some_and(|hint| hint.contains("count again")));
    test.keys("1");
    assert_eq!(test.held(), 2);
}

/// The app is not active: its window is drawn on, and nobody sees it.
#[gpui::test]
fn what_is_drawn_while_the_app_is_inactive_was_not_seen(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase::{Active, Inactive};
    let mut test = connected(cx, "default", &[]);
    test.open();
    test.pass();
    let phase = |test: &mut Test<'_>, phase| {
        test.view
            .update(test.cx, |this, cx| this.lifecycle(phase, cx));
        test.cx.run_until_parked();
    };
    phase(&mut test, Inactive);
    let value = permission(2, "make");
    test.slot(4, value.clone());
    test.wait("the card", |this| this.answer_deck_waiting() == 1);
    test.pass();
    assert_eq!(test.read(|this| this.shell.deck.deck.unseen()), (1, 1));
    phase(&mut test, Active);
    test.keys("1");
    assert_eq!(test.held(), 0);
    // A recommendation that comes meanwhile is news as well.
    test.pass();
    phase(&mut test, Inactive);
    test.recommend(4, recommend(&value, "stop", "low"));
    phase(&mut test, Active);
    test.keys("enter");
    assert_eq!(test.held(), 0);
    test.pass();
    // Both presses did nothing: what Return would send is read first.
    test.slowly("enter");
    assert_eq!((test.held(), test.spelled()), (0, true));
    test.keys("enter");
    assert_eq!(test.held(), 1);
}

/// Words kept for the whole form: the button that says that it keeps some
/// opens them.
#[gpui::test]
fn reply_opens_the_words_that_wait(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, three())]);
    test.open_with(1);
    test.slowly("3");
    test.cx.simulate_input("ask me tomorrow");
    test.slowly("escape 1 1 1 enter");
    assert_eq!(test.held(), 0);
    assert!(test.says().is_some_and(|hint| hint.contains("Reply")));
    test.click("answer-deck-reply");
    assert_eq!(test.field(), "ask me tomorrow");
    test.pass();
    test.keys("cmd-a backspace escape");
    test.pass();
    test.slowly("enter");
    assert_eq!(test.held(), 1);
    assert_eq!(test.sent(1)[0]["answer"]["choice"], "answer");
}

/// The question whose options are on the buttons is on the screen as well.
#[gpui::test]
fn the_next_question_is_in_sight(cx: &mut TestAppContext) {
    let asks = (1..=4).map(|number| {
        let mut ask = ask(
            &format!("Question {number}?"),
            false,
            &["Yes", "No", "Later", "Skip"],
        );
        for option in ask["options"].as_array_mut().into_iter().flatten() {
            option["description"] = "What this means for the service and its data".into();
        }
        ask
    });
    let mut test = connected(cx, "default", &[(3, set(&asks.collect::<Vec<_>>()))]);
    test.open_with(1);
    test.resize(1194., 834.);
    for number in 1..=4 {
        let whole = test.read(|this| {
            let item = this.shell.deck.deck.current();
            let card = item.and_then(|item| item.card())?;
            let rows = &card.evidence.rows;
            let at = rows.iter().position(|row| {
                matches!(row, crate::ask::rows::Row::Line(line)
                    if &*line.text == format!("Question {number}?").as_str())
            })?;
            let visit = this.shell.deck.visit.as_ref()?;
            let (view, row) = (
                visit.rows.viewport_bounds(),
                visit.rows.bounds_for_item(at)?,
            );
            Some(row.top() >= view.top() && row.bottom() <= view.bottom())
        });
        assert_eq!(whole, Some(true), "{number}");
        test.slowly("1");
    }
}
