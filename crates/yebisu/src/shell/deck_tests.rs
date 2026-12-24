//! The deck in a window, over the mock Herdr 2 core: real presses and keys
//! through GPUI, and what reached the host's documents.
use super::*;
use crate::{
    ask::deck::{Void, press::Caution},
    ask::test_support::{digest_of, edit, form, permission, recommend, settled, with_card},
    core_mock::Host,
    shell::footer::keys::KeyOwner,
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, size};
use serde_json::{Value, json};

const HOST: &str = "me@pro-dev";
const BOUND: Duration = Duration::from_secs(20);
/// Past `press::GUARD`.
const READ: Duration = Duration::from_millis(420);

struct Test<'a> {
    view: Entity<Smoke>,
    host: Host,
    /// What reached a terminal of the mock core.
    wire: std::sync::mpsc::Receiver<(u32, Vec<u8>)>,
    cx: &'a mut VisualTestContext,
}

/// A window connected to `session` of a mock host with `slots`.
fn connected<'a>(cx: &'a mut TestAppContext, session: &str, slots: &[(u8, Value)]) -> Test<'a> {
    let host = Host::default();
    for (slot, value) in slots {
        host.doc()
            .set_named_silent(&crate::ask::slot_name(*slot), value.clone());
    }
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (backend, wire) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let dialed = host.clone();
    view.update(cx, |this, cx| {
        this.setup.busy = false;
        this.setup.hosts = vec![HOST.into()];
        this.shell.deck.links.enabled = true;
        this.shell.deck.links.dial = Some(std::sync::Arc::new(move |_: &str| {
            dialed.recorded(false).map(|(backend, _)| backend)
        }));
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(HOST.into(), session.into(), None, cx)
            .unwrap_or_else(|e| panic!("connect: {e}"));
    });
    let mut test = Test {
        view,
        host,
        wire,
        cx,
    };
    test.wait("connection", |this| this.terminal.live.connected);
    test
}

impl Test<'_> {
    fn wait(&mut self, what: &str, ready: impl Fn(&Smoke) -> bool) {
        let deadline = Instant::now() + BOUND;
        loop {
            let done = self.view.update(self.cx, |this, cx| {
                this.poll_terminal(cx);
                this.poll_answer_deck(cx);
                ready(this)
            });
            self.cx.run_until_parked();
            if done {
                return;
            }
            assert!(Instant::now() < deadline, "no {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn open(&mut self) {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |this, cx| this.open_answer_deck(window, cx));
        });
        self.cx.run_until_parked();
        assert!(self.read(|this| this.answer_deck_open()));
    }

    fn read<R>(&mut self, read: impl FnOnce(&Smoke) -> R) -> R {
        self.view.read_with(self.cx, |this, _| read(this))
    }

    /// The deck open with `count` cards, looked at long enough to press.
    fn open_with(&mut self, count: usize) {
        self.open();
        self.wait("cards", |this| this.answer_deck_waiting() == count);
        self.pass();
    }

    fn pass(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
        std::thread::sleep(READ);
        self.cx.run_until_parked();
    }

    fn click(&mut self, name: &'static str) {
        let bounds = self
            .cx
            .debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is not drawn"));
        self.cx.simulate_click(bounds.center(), Modifiers::none());
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// The answers written so far, as the host's documents hold them.
    fn written(&self) -> Vec<Value> {
        self.host
            .doc()
            .sets()
            .into_iter()
            .map(|(value, _)| value)
            .collect()
    }

    fn wait_written(&mut self, count: usize) -> Vec<Value> {
        let deadline = Instant::now() + BOUND;
        while self.written().len() < count {
            assert!(Instant::now() < deadline, "written: {:?}", self.written());
            std::thread::sleep(Duration::from_millis(5));
        }
        self.written()
    }

    /// The command of the card on the screen.
    fn command(&mut self) -> String {
        self.read(|this| {
            let item = this.shell.deck.deck.current();
            let card = item.and_then(|item| item.card());
            card.map(|card| card.question.command.clone())
                .unwrap_or_default()
        })
    }

    fn standing(&mut self) -> Option<Standing> {
        self.read(|this| this.shell.deck.deck.front().map(|front| front.standing))
    }

    /// The held answers have waited long enough, and are written.
    fn sent(&mut self, count: usize) -> Vec<Value> {
        self.wait("no held answer", |this| this.shell.deck.deck.held() == 0);
        self.wait_written(count)
    }

    fn center(&mut self, name: &'static str) -> gpui::Point<gpui::Pixels> {
        let bounds = self.cx.debug_bounds(name);
        bounds
            .unwrap_or_else(|| panic!("{name} is not drawn"))
            .center()
    }

    /// A finger's gesture at one place, as GPUI hands it over.
    fn touch(&mut self, phase: gpui::TouchPhase, at: gpui::Point<gpui::Pixels>) {
        self.cx.simulate_event(gpui::TouchDragEvent {
            phase,
            start_position: at,
            position: at,
        });
        self.cx.run_until_parked();
    }

    /// The worker has had time to write, and wrote nothing.
    fn nothing_written(&mut self) {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(self.written(), Vec::<Value>::new());
    }
}

#[gpui::test]
fn one_press_answers_and_the_next_card_is_there(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.wait("the count before the deck opens", |this| {
        this.answer_deck_waiting() == 2
    });
    test.open_with(2);
    assert_eq!(test.command(), "npm test");
    test.click("answer-deck-choice-1");
    assert_eq!(test.command(), "make", "at once");
    assert_eq!(test.written(), Vec::<Value>::new(), "it can be undone");
    assert!(test.cx.debug_bounds("answer-deck-undo").is_some());
    let written = test.sent(1);
    assert_eq!(written[0]["id"], slots[0].1["id"]);
    assert_eq!(written[0]["shown_digest"], digest_of(&slots[0].1));
    assert_eq!(written[0]["answer"], json!({"choice": "allow"}));
    let own = written[0]["answer_id"].as_str().unwrap_or_default();
    assert_eq!(own.len(), 32, "its own mark");
    // The helper took it: nothing is on the way any more.
    test.host
        .doc()
        .set_named(&crate::ask::slot_name(3), settled(1, "received", Some(own)));
    test.wait("delivery", |this| this.shell.deck.deck.on_the_way() == 0);
    test.pass();
    test.keys("3");
    let written = test.sent(2);
    assert_eq!(written[1]["id"], slots[1].1["id"]);
    assert_eq!(written[1]["answer"]["choice"], "stop");
    assert_ne!(written[1]["answer_id"], written[0]["answer_id"]);
    test.wait("an empty deck", |this| this.answer_deck_waiting() == 0);
    assert!(test.cx.debug_bounds("answer-deck-end").is_some());
    assert!(test.wire.try_recv().is_err(), "no terminal got a byte");
}

#[gpui::test]
fn undo_sends_nothing_and_brings_the_card_back(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.keys("1");
    assert_eq!(test.command(), "make");
    test.keys("u");
    assert_eq!(test.command(), "npm test");
    std::thread::sleep(crate::ask::deck::HOLD);
    test.wait("a poll", |_| true);
    test.nothing_written();
    test.pass();
    test.keys("3");
    assert_eq!(test.sent(1)[0]["answer"]["choice"], "stop");
}

/// A finger rests on a choice while the card under it is replaced: lifting
/// it answers nothing.
#[gpui::test]
fn a_finger_on_a_card_that_goes_away_presses_nothing(cx: &mut TestAppContext) {
    use gpui::TouchPhase::{Ended, Started};
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    let at = test.center("answer-deck-choice-1");
    test.touch(Started, at);
    // A key answers the card meanwhile, and the next one is there for long.
    test.keys("3");
    test.pass();
    assert_eq!(test.command(), "make");
    test.touch(Ended, at);
    assert_eq!(test.command(), "make");
    let written = test.sent(1);
    std::thread::sleep(crate::ask::deck::HOLD);
    test.wait("a poll", |_| true);
    assert_eq!(test.written(), written, "only the key's answer");
    // The same gesture on one card answers it.
    test.touch(Started, at);
    test.touch(Ended, at);
    assert_eq!(test.sent(2)[1]["answer"]["choice"], "allow");
}

#[gpui::test]
fn a_question_that_changes_loses_its_buttons_and_keeps_its_words(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.open_with(1);
    let at = test.center("answer-deck-choice-1");
    let none = Modifiers::none();
    test.cx.simulate_mouse_down(at, MouseButton::Left, none);
    test.host
        .doc()
        .set_named(&crate::ask::slot_name(3), permission(1, "rm -rf ~"));
    test.wait("the change", |this| {
        let front = this.shell.deck.deck.front();
        front.is_some_and(|front| front.standing == Standing::Void(Void::Changed))
    });
    test.pass();
    assert_eq!(test.command(), "npm test");
    assert!(test.cx.debug_bounds("answer-deck-choice-1").is_none());
    test.cx.simulate_mouse_up(at, MouseButton::Left, none);
    test.keys("1");
    assert_eq!(test.command(), "npm test");
    // The new words are a card of their own, and take two steps.
    test.click("answer-deck-next");
    assert_eq!(test.command(), "rm -rf ~");
    assert!(test.cx.debug_bounds("answer-deck-flag").is_some());
    test.pass();
    test.click("answer-deck-choice-1");
    test.nothing_written();
    test.click("answer-deck-confirm");
    let written = test.sent(1);
    assert_eq!(
        written[0]["shown_digest"],
        digest_of(&permission(1, "rm -rf ~"))
    );
}

#[gpui::test]
fn a_change_while_an_answer_is_held_drops_it(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.open_with(1);
    test.keys("1");
    test.host
        .doc()
        .set_named(&crate::ask::slot_name(3), permission(1, "rm -rf ~"));
    test.wait("the dropped answer", |this| {
        this.shell.deck.deck.held() == 0
    });
    std::thread::sleep(crate::ask::deck::HOLD);
    test.wait("a poll", |_| true);
    test.nothing_written();
    assert_eq!(test.read(|this| this.answer_deck_waiting()), 1);
}

#[gpui::test]
fn a_press_in_the_first_moment_does_nothing(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    // A quick double tap answers the first card, not the one behind it.
    let at = test.center("answer-deck-choice-1");
    let begun = Instant::now();
    test.cx.simulate_click(at, Modifiers::none());
    test.cx.simulate_click(at, Modifiers::none());
    // A loaded host may not have been quick: `press_tests.rs` has the clock.
    if begun.elapsed() < crate::ask::deck::press::GUARD {
        assert_eq!(test.command(), "make");
        assert_eq!(test.sent(1).len(), 1);
    }
}

#[gpui::test]
fn return_takes_the_recommendation_and_a_held_key_answers_once(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    for (slot, value) in &slots {
        test.host.doc().set_named(
            &crate::ask::recommendation_name(*slot),
            recommend(value, "stop", "low"),
        );
    }
    test.wait("recommendations", |this| {
        let mut items = this.shell.deck.deck.items();
        items.all(|item| item.recommendation().is_some()) && this.answer_deck_waiting() == 2
    });
    test.open_with(2);
    let mut held = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap_or_else(|e| panic!("{e}")),
        is_held: false,
        prefer_character_input: false,
    };
    test.cx.simulate_event(held.clone());
    test.pass();
    assert_eq!(test.command(), "make");
    held.is_held = true;
    test.cx.simulate_event(held);
    test.cx.run_until_parked();
    assert_eq!(test.command(), "make", "a held key is no second press");
    let written = test.sent(1);
    assert_eq!(written[0]["answer"], json!({"choice": "stop"}));
}

#[gpui::test]
fn typed_words_are_text_and_never_choices(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.open_with(1);
    test.keys("r");
    let field = test.read(|this| this.shell.deck.visit.as_ref().map(|v| v.field.clone()));
    let field = field.unwrap_or_else(|| panic!("closed"));
    test.cx.simulate_input("1jo");
    test.cx.run_until_parked();
    assert_eq!(field.read_with(test.cx, |f, _| f.text().to_owned()), "1jo");
    // An IME composes: Return and Escape are its keys, and a press on Send
    // does not send half a word.
    test.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            use gpui::EntityInputHandler as _;
            field.replace_and_mark_text_in_range(None, "さきに", None, window, cx);
        });
    });
    test.keys("cmd-enter");
    test.keys("escape");
    test.click("answer-deck-send-text");
    assert_eq!(test.read(|this| this.shell.deck.deck.held()), 0);
    assert!(test.read(|this| this.answer_deck_open()));
    test.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            use gpui::EntityInputHandler as _;
            field.replace_text_in_range(None, "先に", window, cx);
        });
    });
    // Return is a line of its own.
    test.keys("enter");
    test.cx.simulate_input("x");
    test.keys("cmd-enter");
    let written = test.sent(1);
    assert_eq!(
        written[0]["answer"],
        json!({"choice": "tell", "text": "1jo先に\nx"})
    );
}

#[gpui::test]
fn words_stay_with_their_card(cx: &mut TestAppContext) {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.keys("r");
    test.cx.simulate_input("later");
    test.keys("escape");
    assert!(
        test.read(|this| this.answer_deck_open()),
        "only the field closes"
    );
    // Yes takes no text, so it is not pressed past the words.
    test.keys("1");
    assert_eq!(test.command(), "npm test");
    test.keys("right");
    test.pass();
    assert_eq!(test.command(), "make");
    test.keys("1");
    test.pass();
    assert_eq!(test.command(), "npm test");
    test.keys("r cmd-enter");
    let written = test.sent(2);
    assert_eq!(written[0]["answer"], json!({"choice": "allow"}));
    assert_eq!(
        written[1]["answer"],
        json!({"choice": "tell", "text": "later"})
    );
}

#[gpui::test]
fn a_lasting_permission_takes_two_different_steps(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.open_with(1);
    test.click("answer-deck-choice-2");
    test.click("answer-deck-choice-2");
    test.keys("2");
    assert_eq!(test.read(|this| this.shell.deck.deck.held()), 0);
    test.click("answer-deck-confirm");
    assert_eq!(test.sent(1)[0]["answer"]["choice"], "always");
}

#[gpui::test]
fn a_set_is_answered_with_digits_and_return(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, form(1, 2))]);
    test.open_with(1);
    test.keys("2");
    assert_eq!(test.read(|this| this.shell.deck.deck.draft().active), 1);
    test.keys("1 2 enter");
    assert_eq!(
        test.sent(1)[0]["answer"],
        json!({"choice": "answer", "answers": [
            {"options": [1], "text": ""},
            {"options": [0, 1], "text": ""}]})
    );
}

#[gpui::test]
fn a_host_that_shows_another_space_is_read_while_the_deck_is_open(cx: &mut TestAppContext) {
    let mut test = connected(cx, "space-1", &[(3, permission(1, "npm test"))]);
    for _ in 0..20 {
        test.wait("a poll", |_| true);
    }
    assert_eq!(test.read(|this| this.answer_deck_waiting()), 0);
    assert!(
        test.read(|this| this.shell.deck.links.hosts().is_empty()),
        "no dial"
    );
    test.open_with(1);
    test.keys("1");
    // Closing sends what is held, and the connection stays until the answer
    // is taken.
    test.keys("escape");
    let written = test.wait_written(1);
    assert_eq!(test.read(|this| this.shell.deck.links.hosts().len()), 1);
    let own = written[0]["answer_id"].as_str();
    test.host
        .doc()
        .set_named(&crate::ask::slot_name(3), settled(1, "received", own));
    test.wait("the end of the connection", |this| {
        this.shell.deck.links.hosts().is_empty()
    });
}

#[gpui::test]
fn the_deck_has_the_keys_and_gives_them_back(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    let view = test.view.clone();
    test.cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    test.cx.run_until_parked();
    test.keys("cmd-j");
    assert!(
        test.read(|this| this.answer_deck_open()),
        "Command J opens it"
    );
    test.cx.update(|window, cx| {
        view.update(cx, |this, _| {
            assert_eq!(this.key_owner(), KeyOwner::AnswerDeck);
            assert!(!this.terminal_owns_text_input());
            assert!(!this.terminal_focus.is_focused(window));
        });
    });
    // Keys that mean nothing here reach nobody.
    test.keys("l s q ctrl-c");
    assert!(test.wire.try_recv().is_err());
    test.keys("cmd-j");
    assert!(!test.read(|this| this.answer_deck_open()));
    assert_eq!(test.read(|this| this.key_owner()), KeyOwner::Terminal);
    test.nothing_written();
}

/// A digit that is still down when the deck closes repeats into the
/// terminal otherwise.
#[gpui::test]
fn a_key_held_while_the_deck_closes_does_not_reach_the_terminal(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.open_with(1);
    let mut digit = gpui::KeyDownEvent {
        keystroke: gpui::Keystroke::parse("9").unwrap_or_else(|e| panic!("{e}")),
        is_held: false,
        prefer_character_input: false,
    };
    test.cx.simulate_event(digit.clone());
    let view = test.view.clone();
    test.cx.update(|window, cx| {
        view.update(cx, |this, cx| this.close_answer_deck(window, cx));
    });
    test.pass();
    assert!(test.read(|this| this.actions.consumed.contains("9")));
    digit.is_held = true;
    test.cx.simulate_event(digit);
    test.pass();
    assert!(test.wire.try_recv().is_err());
}

#[gpui::test]
fn leaving_the_app_sends_what_is_held_or_brings_it_back(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase::Background;
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test.keys("1");
    test.view
        .update(test.cx, |this, _| this.deck_lifecycle(Background, false));
    assert_eq!(test.command(), "npm test", "it comes back unanswered");
    test.nothing_written();
    test.pass();
    test.keys("1");
    test.view
        .update(test.cx, |this, _| this.deck_lifecycle(Background, true));
    assert_eq!(test.wait_written(1)[0]["answer"]["choice"], "allow");
}

fn in_session(value: &Value, session: &str, hidden: bool) -> Value {
    with_card(value, |card| {
        card["session"] = session.into();
        card["dialog_hidden"] = hidden.into();
    })
}

#[gpui::test]
fn open_terminal_shows_the_terminal_that_asks(cx: &mut TestAppContext) {
    for hidden in [false, true] {
        let value = in_session(&permission(2, "npm test"), "space-9", hidden);
        let mut test = connected(cx, "default", &[(3, value)]);
        test.open_with(1);
        let (backend, _wire) = test
            .host
            .recorded(false)
            .unwrap_or_else(|e| panic!("mock core: {e}"));
        test.view.update(test.cx, |this, _| {
            this.terminal.core_test_backend = Some(backend);
        });
        test.keys("t");
        assert!(!test.read(|this| this.answer_deck_open()));
        test.wait("the other space", |this| {
            let core = this.terminal.core.as_ref();
            core.is_some_and(|core| core.name() == "space-9")
        });
        if hidden {
            // Its dialog comes up only when the helper lets go.
            let written = test.wait_written(1);
            assert_eq!(written[0]["answer"], json!({"choice": "release"}));
        } else {
            test.nothing_written();
        }
    }
}

#[gpui::test]
fn choices_stay_in_view_beside_a_long_diff(cx: &mut TestAppContext) {
    let lines = vec![("+", "a line of the new file"); 5000];
    let mut test = connected(cx, "default", &[(3, edit(1, "/w/app/big.txt", &lines))]);
    test.open_with(1);
    for (width, height) in [
        (1366., 1024.),
        (1133., 744.),
        (834., 1194.),
        (507., 1024.),
        (375., 700.),
    ] {
        test.cx.simulate_resize(size(px(width), px(height)));
        test.pass();
        for name in [
            "answer-deck-choice-1",
            "answer-deck-terminal",
            "answer-deck-unseen",
            "answer-deck-recommendation",
        ] {
            let bounds = test
                .cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("{name} at {width}"));
            assert!(
                bounds.left() >= px(0.)
                    && bounds.right() <= px(width)
                    && bounds.top() >= px(0.)
                    && bounds.bottom() <= px(height),
                "{name} at {width}x{height}: {bounds:?}"
            );
        }
    }
    // Most of it was never in sight.
    test.keys("1");
    let armed = test.read(|this| this.shell.deck.deck.armed(Instant::now()).cloned());
    let caution = armed.map(|armed| armed.caution);
    assert!(
        matches!(caution, Some(Caution::NotSeen(1..5000))),
        "{caution:?}"
    );
}

/// The built-in night of the QA mode from the first card to the end, with
/// Return where a recommendation can be taken and a digit where it cannot.
#[gpui::test]
fn a_whole_night_is_answered(cx: &mut TestAppContext) {
    let night = qa::Night::load().unwrap_or_else(|e| panic!("{e}"));
    let cards = night.cards();
    let mut test = connected(cx, "default", &[]);
    night
        .play(&test.host, Duration::from_secs(30))
        .unwrap_or_else(|e| panic!("{e}"));
    test.view.update(test.cx, |this, _| {
        // The slots were filled without an event: read them all again.
        this.shell.deck.links.forget_hosts();
    });
    test.wait("the night", |this| this.answer_deck_waiting() == cards);
    test.open_with(cards);
    let mut presses = 0;
    while test.standing().is_some() {
        presses += 1;
        assert!(presses < 4 * cards, "the night does not end");
        test.pass();
        let before = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        test.keys("enter");
        let now = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        if now == before && test.standing() == Some(Standing::Live) {
            // It takes two steps: the first number, then Return.
            test.keys("1 enter");
        }
        test.wait("a poll", |_| true);
    }
    test.wait("every receipt", |this| {
        this.shell.deck.deck.on_the_way() == 0 && this.shell.deck.deck.held() == 0
    });
    let state = test.read(|this| this.answer_deck_state(view::Class::Wide));
    // One question changed before it was reached, one came later.
    assert_eq!(state["answered"], cards + 1, "{state}");
    assert_eq!(state["received"], cards + 1, "{state}");
    assert_eq!(
        (&state["phase"], &state["problems"]),
        (&json!("end"), &json!(0))
    );
    // Every answer names the words that stood in the slot it was written to.
    for (value, _) in test.host.doc().sets() {
        assert_eq!(value["shown_digest"].as_str().map(str::len), Some(64));
    }
}
