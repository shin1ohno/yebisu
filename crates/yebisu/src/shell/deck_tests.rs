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

#[path = "deck_tests/after.rs"]
mod after;
#[path = "deck_tests/hosts.rs"]
mod hosts;
#[path = "deck_tests/order.rs"]
mod order;
#[path = "deck_tests/pointer.rs"]
mod pointer;
#[path = "deck_tests/screen.rs"]
mod screen;
#[path = "deck_tests/typing.rs"]
mod typing;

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
    start(cx, session, host_with(slots), |_| {})
}

fn host_with(slots: &[(u8, Value)]) -> Host {
    let host = Host::default();
    for (slot, value) in slots {
        host.doc()
            .set_named_silent(&crate::ask::slot_name(*slot), value.clone());
    }
    host
}

/// The app starts beside `host`; `before` runs before it connects.
fn start<'a>(
    cx: &'a mut TestAppContext,
    session: &str,
    host: Host,
    before: impl FnOnce(&mut Smoke),
) -> Test<'a> {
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
        before(this);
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

    fn slot(&self, slot: u8, value: Value) {
        self.host
            .doc()
            .set_named(&crate::ask::slot_name(slot), value);
    }

    fn recommend(&mut self, slot: u8, made: Value) {
        self.host
            .doc()
            .set_named(&crate::ask::recommendation_name(slot), made.clone());
        self.wait("the recommendation", |this| {
            let mut items = this.shell.deck.deck.items();
            items.any(|item| {
                item.drawn().is_some_and(|drawn| drawn.slot == slot)
                    && item.recommendation().is_some_and(|shown| {
                        made["choice"] == shown.choice.as_str()
                            && made["text"] == shown.text.as_str()
                    })
            })
        });
        // Past the moment in which it changes no press.
        std::thread::sleep(crate::ask::deck::press::GUARD);
        self.pass();
    }

    fn drawn(&mut self, name: &'static str) -> bool {
        self.cx.debug_bounds(name).is_some()
    }

    /// The text in the field.
    fn field(&mut self) -> String {
        let field = self.read(|this| this.shell.deck.visit.as_ref().map(|v| v.field.clone()));
        let field = field.unwrap_or_else(|| panic!("closed"));
        field.read_with(self.cx, |field, _| field.text().to_owned())
    }

    /// The field has the keys.
    fn types(&mut self) -> bool {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            let visit = view.read(cx).shell.deck.visit.as_ref();
            visit.is_some_and(|visit| visit.field.read(cx).focus_handle().is_focused(window))
        })
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    /// The same with a look at the screen after each.
    fn slowly(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.keys(key);
            self.pass();
        }
    }

    fn resize(&mut self, width: f32, height: f32) {
        self.cx.simulate_resize(size(px(width), px(height)));
        self.pass();
    }

    /// A raw touch, as UIKit's reaches GPUI: it is claimed, or it becomes a
    /// pan or a click.
    fn finger(&mut self, phase: gpui::TouchPhase, at: gpui::Point<gpui::Pixels>) {
        self.cx.simulate_event(gpui::TouchEvent {
            id: gpui::TouchId(7),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
        self.cx.run_until_parked();
    }

    fn held(&mut self) -> usize {
        self.read(|this| this.shell.deck.deck.held())
    }

    fn typing(&mut self) -> bool {
        self.read(|this| this.shell.deck.deck.draft().typing.is_some())
    }

    /// The second step's own rows stand in the place of the card.
    fn spelled(&mut self) -> bool {
        self.drawn("answer-deck-spelled")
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
        self.slide(phase, at, at);
    }

    /// The same for a finger that went down at `from`.
    fn slide(
        &mut self,
        phase: gpui::TouchPhase,
        from: gpui::Point<gpui::Pixels>,
        at: gpui::Point<gpui::Pixels>,
    ) {
        self.cx.simulate_event(gpui::TouchDragEvent {
            phase,
            start_position: from,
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
    test.pass();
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
    // A loaded host may not be quick enough at the first attempt.
    for _ in 0..20 {
        // A quick double tap answers the first card, not the one behind it.
        let at = test.center("answer-deck-choice-1");
        let begun = Instant::now();
        test.cx.simulate_click(at, Modifiers::none());
        test.cx.simulate_click(at, Modifiers::none());
        if begun.elapsed() < crate::ask::deck::press::GUARD {
            assert_eq!(test.command(), "make");
            assert_eq!(test.sent(1).len(), 1);
            return;
        }
        while test.read(|this| this.shell.deck.deck.held() > 0) {
            test.keys("u");
        }
        test.pass();
        assert_eq!(test.command(), "npm test", "both are back");
    }
    panic!("no double tap was quick enough");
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
    test.pass();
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
    test.slowly("r cmd-enter");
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
    test.pass();
    test.click("answer-deck-confirm");
    assert_eq!(test.sent(1)[0]["answer"]["choice"], "always");
}

#[gpui::test]
fn a_set_is_answered_with_digits_and_return(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, form(1, 2))]);
    test.open_with(1);
    test.keys("2");
    assert_eq!(test.read(|this| this.shell.deck.deck.draft().active), 1);
    // The next question's options stand where the others stood.
    test.pass();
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
    assert!(test.read(|this| this.shell.deck.links.reads(HOST)));
    let own = written[0]["answer_id"].as_str();
    test.slot(3, settled(1, "received", own));
    test.wait("the end of the connection", |this| {
        !this.shell.deck.links.reads(HOST)
    });
    // It is delivered, and can still turn out to have had no effect: the
    // next reading of that host tells. Until then it is not forgotten.
    for _ in 0..30 {
        test.wait("a poll", |_| true);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(test.read(|this| this.shell.deck.links.hosts().len()), 1);
    test.slot(3, settled(1, "superseded", own));
    test.open();
    test.wait("the note", |this| {
        this.shell.deck.deck.record().notes().len() == 1
    });
    assert_eq!(test.read(|this| this.shell.deck.deck.on_the_way()), 0);
    test.keys("escape");
    test.wait("the end of its record", |this| {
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

#[cfg(not(target_os = "ios"))]
#[gpui::test]
fn leaving_the_app_sends_what_is_held_or_brings_it_back(cx: &mut TestAppContext) {
    use crate::grace::seams;
    use gpui::AppLifecyclePhase::{Active, Background, Inactive};
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    let phase = |test: &mut Test<'_>, phase| {
        let view = test.view.clone();
        view.update(test.cx, |this, cx| this.lifecycle(phase, cx));
        test.cx.run_until_parked();
    };
    // A finger that is down when the app goes away presses nothing later.
    let at = test.center("answer-deck-choice-1");
    test.touch(gpui::TouchPhase::Started, at);
    phase(&mut test, Inactive);
    phase(&mut test, Active);
    test.touch(gpui::TouchPhase::Ended, at);
    assert_eq!(test.read(|this| this.shell.deck.deck.held()), 0);
    test.pass();
    // The system grants the time to send it.
    test.view
        .update(test.cx, |this, _| this.grace.begin = seams::granted);
    test.keys("1");
    phase(&mut test, Inactive);
    phase(&mut test, Background);
    assert_eq!(test.wait_written(1)[0]["answer"]["choice"], "allow");
    phase(&mut test, Active);
    test.wait("the other card", |this| {
        this.terminal.live.connected && this.answer_deck_waiting() == 1
    });
    test.pass();
    assert_eq!(test.command(), "make");
    // And now it does not.
    test.view
        .update(test.cx, |this, _| this.grace.begin = seams::refused);
    test.keys("1");
    phase(&mut test, Inactive);
    phase(&mut test, Background);
    assert_eq!(test.read(|this| this.shell.deck.deck.held()), 0);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(test.written().len(), 1, "it comes back unanswered");
}

/// Hosts that are not read are named, with cards on the screen too.
#[gpui::test]
fn what_is_out_of_sight_is_counted_and_one_press_away(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[(3, permission(1, "npm test"))]);
    test.view.update(test.cx, |this, _| {
        this.setup.hosts.push("me@away".into());
    });
    test.open_with(1);
    let gaps = test.read(|this| this.deck_gaps());
    assert!(
        gaps.iter().any(|gap| gap.contains("away is not connected")),
        "{gaps:?}"
    );
    test.click("answer-deck-gaps");
    assert!(test.cx.debug_bounds("answer-deck-message").is_some());
    // The card can still be answered, and Escape brings its words back.
    test.keys("escape");
    assert!(test.cx.debug_bounds("answer-deck-message").is_none());
    assert!(test.read(|this| this.answer_deck_open()));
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
        test.keys("cmd-o");
        test.wait("the other space", |this| {
            let core = this.terminal.core.as_ref();
            core.is_some_and(|core| core.name() == "space-9") && !this.answer_deck_open()
        });
        assert!(!test.read(|this| this.answer_deck_open()));
        assert_eq!(test.read(|this| this.key_owner()), KeyOwner::Terminal);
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

/// Every part of the decision has a place of its own, in every class and for
/// every kind of card, and the places are the same from card to card.
#[gpui::test]
fn the_parts_of_the_decision_do_not_overlap(cx: &mut TestAppContext) {
    let set = form(2, 2);
    let mut ticked = recommend(&set, "answer", "low");
    ticked["answers"] = json!([{"options": [0], "text": ""}, {"options": [1], "text": ""}]);
    let warned = crate::ask::test_support::with_question(&permission(3, "make"), |question| {
        question["warnings"] = json!([{"code": "outside_project", "path": "/etc/hosts"}]);
    });
    let slots = [(3, permission(1, "npm test")), (4, set), (5, warned)];
    let mut test = connected(cx, "default", &slots);
    test.host
        .doc()
        .set_named(&crate::ask::recommendation_name(4), ticked);
    test.open_with(3);
    for (width, height) in [
        (1366., 1024.),
        (1133., 744.),
        (1024., 768.),
        (834., 1194.),
        (507., 1024.),
        (375., 700.),
    ] {
        test.cx.simulate_resize(size(px(width), px(height)));
        let mut places = Vec::new();
        for card in 0..slots.len() {
            test.pass();
            let names = [
                "answer-deck-recommendation",
                "answer-deck-confirm-row",
                "answer-deck-alerts",
                "answer-deck-steps",
                "answer-deck-choice-1",
                "answer-deck-choice-2",
                "answer-deck-choice-3",
                "answer-deck-choice-4",
                "answer-deck-more",
                "answer-deck-reply",
                "answer-deck-terminal",
            ];
            let area = test.cx.debug_bounds("answer-deck-decision");
            let area = area.unwrap_or_else(|| panic!("no decision at {width}"));
            let drawn = names
                .into_iter()
                .filter_map(|name| Some((name, test.cx.debug_bounds(name)?)))
                .collect::<Vec<_>>();
            for (index, (name, bounds)) in drawn.iter().enumerate() {
                let inside = area.contains(&bounds.origin) && area.contains(&bounds.center());
                assert!(
                    inside && bounds.bottom() <= area.bottom() + px(1.),
                    "{name} of card {card} at {width}x{height}: {bounds:?} in {area:?}"
                );
                for (other, its) in &drawn[index + 1..] {
                    let shared = bounds.intersect(its);
                    let apart = shared.size.width <= px(1.) || shared.size.height <= px(1.);
                    assert!(
                        apart,
                        "{name} and {other} of card {card} at {width}x{height}: {bounds:?} {its:?}"
                    );
                }
            }
            // In a narrow window the row stands in the place of the box.
            let boxes = drawn.iter().take(2).map(|(_, bounds)| *bounds);
            places.push(if width < 560. {
                let first = boxes.take(1).map(|first| (first.left(), first.center()));
                (first.collect::<Vec<_>>(), Vec::new())
            } else {
                (Vec::new(), boxes.collect::<Vec<_>>())
            });
            test.keys("right");
        }
        assert!(
            places.iter().all(|place| *place == places[0]),
            "the box and the row move at {width}x{height}: {places:?}"
        );
    }
}

/// The built-in night of the QA mode from the first card to the end, with
/// Return where a recommendation can be taken and a digit where it cannot.
#[gpui::test]
fn a_whole_night_is_answered(cx: &mut TestAppContext) {
    let night = qa::Night::load().unwrap_or_else(|e| panic!("{e}"));
    let cards = night.cards();
    let mut test = connected(cx, "default", &[]);
    night
        .clone()
        .play(&test.host, Duration::from_secs(30))
        .unwrap_or_else(|e| panic!("{e}"));
    test.view.update(test.cx, |this, _| {
        // The slots were filled without an event: read them all again.
        this.shell.deck.links.forget_hosts();
    });
    test.wait("the night", |this| this.answer_deck_waiting() == cards);
    test.open_with(cards);
    let mut presses = 0;
    let mut pressed = Vec::new();
    while test.standing().is_some() {
        presses += 1;
        assert!(presses < 4 * cards, "the night does not end");
        test.pass();
        let before = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        let shown = test.read(|this| {
            let item = this.shell.deck.deck.current()?;
            let (card, drawn) = (item.card()?, item.drawn()?);
            let made = item.recommendation();
            let reply = made.and_then(|made| crate::ask::deck::press::recommended(card, made));
            let first = || {
                let first = card.drawn_choices().next();
                let first = first.filter(|_| !card.is_form());
                Some(first.map_or_else(|| "answer".to_owned(), |choice| choice.key.clone()))
            };
            let choice = reply.map(|reply| reply.choice).or_else(first)?;
            Some((drawn.id.clone(), choice))
        });
        test.keys("enter");
        let now = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        if now == before && test.standing() == Some(Standing::Live) {
            // It takes two steps: the first number, then Return.
            test.keys("1 enter");
        }
        let now = test.read(|this| this.shell.deck.deck.current().map(|item| item.key.clone()));
        if now != before {
            pressed.extend(shown);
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
    // Every answer is the one that was pressed, and names the words that
    // stood in the slot it was written to.
    let answers = test.host.doc().sets();
    let answers = answers.iter().filter(|(set, _)| set["state"] == "answered");
    let given = answers.map(|(set, _)| {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        (text(&set["id"]), text(&set["answer"]["choice"]))
    });
    pressed.sort();
    let mut given = given.collect::<Vec<_>>();
    given.sort();
    given.dedup();
    for answer in &given {
        assert!(pressed.contains(answer), "{answer:?} was never pressed");
    }
    assert_eq!(given.len(), cards + 1);
    let mut compared = 0;
    for slot in 0..=u8::MAX {
        for (value, version) in test.host.doc().sets_named(&crate::ask::slot_name(slot)) {
            let asked = night.asked(slot, version);
            let asked = asked.unwrap_or_else(|| panic!("{slot} at {version}"));
            assert_eq!(value["shown_digest"], digest_of(&asked), "{slot}");
            compared += 1;
        }
    }
    assert!(compared > cards);
}
