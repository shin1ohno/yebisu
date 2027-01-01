//! What a finger and a mouse press, and how a press is called off.
use super::*;
use gpui::{
    TouchPhase::{Cancelled, Ended, Moved, Started},
    point,
};

fn two(cx: &mut TestAppContext) -> Test<'_> {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test
}

impl Test<'_> {
    /// No press was made: the same card, and nothing on its way.
    fn untouched(&mut self, command: &str) {
        assert_eq!(self.command(), command);
        assert_eq!(self.read(|this| this.shell.deck.deck.held()), 0);
    }
}

#[gpui::test]
fn a_press_is_called_off_by_sliding_away(cx: &mut TestAppContext) {
    let mut test = two(cx);
    let at = test.center("answer-deck-choice-1");
    let away = at + point(px(0.), px(60.));
    test.touch(Started, at);
    test.slide(Moved, at, away);
    test.slide(Ended, at, away);
    test.untouched("npm test");
    // The system takes the finger away.
    test.touch(Started, at);
    test.touch(Cancelled, at);
    test.untouched("npm test");
    test.touch(Ended, at);
    test.untouched("npm test");
    // Down on one button, up on another.
    let other = test.center("answer-deck-choice-3");
    test.touch(Started, at);
    test.slide(Ended, other, other);
    test.untouched("npm test");
    let none = Modifiers::none();
    test.cx.simulate_mouse_down(at, MouseButton::Left, none);
    test.cx.simulate_mouse_up(other, MouseButton::Left, none);
    test.cx.run_until_parked();
    test.untouched("npm test");
    // And the whole gesture still answers.
    test.touch(Started, at);
    test.touch(Ended, at);
    assert_eq!(test.command(), "make");
}

/// The card under the button that is down is answered by a key.
#[gpui::test]
fn a_press_never_moves_on_to_the_next_card(cx: &mut TestAppContext) {
    let mut test = two(cx);
    let none = Modifiers::none();
    let at = test.center("answer-deck-choice-1");
    test.cx.simulate_mouse_down(at, MouseButton::Left, none);
    test.keys("3");
    test.pass();
    test.cx.simulate_mouse_up(at, MouseButton::Left, none);
    test.cx.run_until_parked();
    assert_eq!(test.command(), "make");
    assert_eq!(test.sent(1)[0]["answer"]["choice"], "stop");
    // Nor does one that is no answer: Later would pass over a card that was
    // never looked at.
    test.slot(5, permission(3, "ls"));
    test.slot(6, permission(4, "pwd"));
    test.wait("two more cards", |this| this.answer_deck_waiting() == 3);
    test.pass();
    let later = test.center("answer-deck-later");
    test.touch(Started, later);
    test.keys("3");
    test.pass();
    assert_eq!(test.command(), "ls");
    test.touch(Ended, later);
    assert_eq!(test.command(), "ls");
    test.touch(Started, later);
    test.touch(Ended, later);
    assert_eq!(test.command(), "pwd");
}

/// A raw touch nobody claims becomes a click where the finger is lifted.
#[gpui::test]
fn the_gaps_between_the_buttons_press_nothing(cx: &mut TestAppContext) {
    let mut test = two(cx);
    let (upper, lower) = ("answer-deck-choice-2", "answer-deck-choice-1");
    let bounds = |test: &mut Test<'_>, name| {
        let bounds = test.cx.debug_bounds(name);
        bounds.unwrap_or_else(|| panic!("{name}"))
    };
    let (one, two) = (bounds(&mut test, upper), bounds(&mut test, lower));
    let (above, below) = if one.top() < two.top() {
        (one, two)
    } else {
        (two, one)
    };
    let gap = point(above.center().x, (above.bottom() + below.top()) / 2.);
    assert!(!above.contains(&gap) && !below.contains(&gap));
    test.finger(Started, gap);
    test.finger(Ended, above.center());
    test.untouched("npm test");
    assert!(
        test.read(|this| this.shell.deck.deck.armed(Instant::now()).is_none()),
        "no choice was touched"
    );
}

/// A note about another answer comes while a finger is on its way.
#[gpui::test]
fn a_note_moves_no_button(cx: &mut TestAppContext) {
    let long = format!("cargo run -- {}", "one two three ".repeat(80));
    let slots = [
        (3, permission(1, &long)),
        (4, permission(2, "make")),
        (5, permission(3, "ls")),
        (6, permission(4, "npm test")),
    ];
    let mut test = connected(cx, "default", &slots);
    test.open_with(4);
    test.keys("3");
    test.pass();
    test.keys("3");
    test.pass();
    let written = test.sent(2);
    const NAMES: [&str; 6] = [
        "answer-deck-choice-1",
        "answer-deck-choice-2",
        "answer-deck-confirm-row",
        "answer-deck-recommendation",
        "answer-deck-reply",
        "answer-deck-terminal",
    ];
    let places = |test: &mut Test<'_>| NAMES.map(|name| test.cx.debug_bounds(name));
    for (width, height) in [(1366., 1024.), (834., 1194.), (375., 700.)] {
        test.cx.simulate_resize(size(px(width), px(height)));
        test.pass();
        let before = places(&mut test);
        // The row that confirms stands in the box's place in a narrow
        // window, and there is nothing to confirm.
        let missing = before.iter().filter(|place| place.is_none()).count();
        assert_eq!(missing, usize::from(width < 560.), "{before:?}");
        for (slot, value) in [3, 4].into_iter().zip(&written) {
            let own = value["answer_id"].as_str();
            let number = u64::from(slot) - 2;
            test.slot(slot, settled(number, "superseded", own));
        }
        test.wait("both notes", |this| {
            this.shell.deck.deck.record().notes().len() == 2
        });
        test.pass();
        assert!(test.drawn("answer-deck-notes"));
        assert!(test.drawn("answer-deck-notes-more"), "the other is counted");
        assert_eq!(places(&mut test), before, "at {width}");
        let note = test.cx.debug_bounds("answer-deck-notes");
        let note = note.unwrap_or_else(|| panic!("note"));
        assert!(note.size.height <= px(60.), "{note:?}");
        if width > 400. {
            continue;
        }
        // OK is about the one that is shown: a double tap puts away one.
        let at = test.center("answer-deck-notes-clear");
        for _ in 0..2 {
            test.finger(Started, at);
            test.finger(Ended, at);
        }
        let left = test.read(|this| this.shell.deck.deck.record().notes().len());
        assert_eq!(left, 1);
        test.pass();
        assert!(!test.drawn("answer-deck-notes-more"));
        assert!(test.drawn("answer-deck-notes"));
        test.click("answer-deck-notes-clear");
        assert!(!test.drawn("answer-deck-notes"));
        assert_eq!(test.written().len(), 2, "no choice was pressed");
    }
}
