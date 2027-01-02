//! Touches, clicks and keys in an unlucky order: a press counts only when
//! the whole of it was on what is drawn now, for long enough, and what began
//! on the deck ends there.
use super::*;
use crate::ask::deck::{Content, Item};
use gpui::{
    ScrollDelta, ScrollEvent, ScrollSource,
    TouchPhase::{Ended, Moved, Started},
    point,
};

fn two(cx: &mut TestAppContext) -> Test<'_> {
    let slots = [(3, permission(1, "npm test")), (4, permission(2, "make"))];
    let mut test = connected(cx, "default", &slots);
    test.open_with(2);
    test
}

impl Test<'_> {
    /// The terminal below the deck is drawn and takes input.
    pub(super) fn terminal(&mut self, mode: &str) {
        self.wait("the terminal", |this| {
            this.terminal.live.surface.is_some() && this.terminal.live.connected
        });
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            window.activate_window();
            view.update(cx, |this, cx| {
                this.terminal.size = None;
                this.refresh_terminal_input();
                this.terminal_focus.focus(window, cx);
                cx.notify();
            });
        });
        self.cx.run_until_parked();
        if mode.is_empty() {
            return;
        }
        self.view.update(self.cx, |this, _| {
            let live = &this.terminal.live;
            let to = crate::terminal_input::destination(live, this.terminal.link.generation);
            let to = to.unwrap_or_else(|| panic!("no destination"));
            let text = sheprd_client::protocol::ClientPaneInputEvent::TextCommit(mode.into());
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("no core"));
            core.send(crate::core::Command::Input(to, text))
                .unwrap_or_else(|e| panic!("{e}"));
        });
        assert!(!self.wired().is_empty(), "the mode is set");
    }

    /// What reached a terminal since the last look.
    fn wired(&mut self) -> Vec<String> {
        for _ in 0..3 {
            settle(Duration::from_millis(150));
            self.wait("a poll", |_| true);
        }
        let bytes = self.wire.try_iter().collect::<Vec<_>>();
        let text = bytes
            .iter()
            .map(|(_, sent)| String::from_utf8_lossy(sent).into_owned());
        text.collect()
    }

    fn tap(&mut self, at: gpui::Point<gpui::Pixels>) {
        self.finger(Started, at);
        self.finger(Ended, at);
    }
}

/// A finger rests on a part of the deck that is no button, or on the page
/// before the first card, or on the terminal; then a card comes under it.
#[gpui::test]
fn a_resting_finger_answers_no_card_that_comes_under_it(cx: &mut TestAppContext) {
    for (width, height) in [(1366., 1024.), (834., 1194.), (375., 700.)] {
        for long in [false, true] {
            let mut test = two(cx);
            test.resize(width, height);
            let at = test.center("answer-deck-choice-1");
            let rest = |test: &mut Test<'_>| {
                test.pass();
                if long {
                    // GPUI offers it as a long press.
                    let clock = test.cx.executor();
                    clock.advance_clock(Duration::from_millis(700));
                    test.cx.run_until_parked();
                }
            };
            // Words are sent with the keyboard meanwhile.
            test.keys("r");
            test.cx.simulate_input("lint first");
            test.pass();
            test.finger(Started, at);
            test.keys("cmd-enter");
            assert_eq!(test.command(), "make");
            rest(&mut test);
            test.finger(Ended, at);
            assert_eq!(test.held(), 1, "{width} {long}");
            // The thumb was on the terminal when the deck opened.
            test.keys("escape");
            clock::pass(READ);
            test.finger(Started, at);
            test.open();
            rest(&mut test);
            test.finger(Ended, at);
            assert_eq!(test.held(), 0, "{width} {long}");
            // The card comes while the finger is on the empty page.
            test.slot(4, Value::Null);
            test.keys("escape");
            test.wait("no card", |this| this.answer_deck_waiting() == 0);
            test.open();
            test.pass();
            assert!(test.drawn("answer-deck-end"));
            test.finger(Started, at);
            test.slot(5, permission(3, "ls"));
            test.wait("a card", |this| this.answer_deck_waiting() == 1);
            rest(&mut test);
            test.finger(Ended, at);
            assert_eq!((test.command().as_str(), test.held()), ("ls", 0));
            // The next touch is one of its own, a long one too.
            test.finger(Started, at);
            rest(&mut test);
            test.finger(Ended, at);
            assert_eq!(test.held(), 1, "{width} {long}");
        }
    }
}

/// The first of two quick taps changes what stands under the second.
#[gpui::test]
fn the_second_of_two_quick_taps_presses_nothing(cx: &mut TestAppContext) {
    for (width, height) in [
        (1366., 1024.),
        (1024., 768.),
        (834., 1194.),
        (507., 1024.),
        (375., 700.),
    ] {
        let plain = with_card(&permission(1, "npm test"), |card| {
            if let Some(all) = card["choices"].as_array_mut() {
                all.retain(|choice| choice["key"] != "always");
            }
        });
        let mut test = connected(cx, "default", &[(3, plain)]);
        test.open_with(1);
        test.resize(width, height);
        test.slowly("r");
        let at = test.center("answer-deck-leave-field");
        test.tap(at);
        test.tap(at);
        assert!(!test.typing());
        assert_eq!(test.held(), 0, "Choices at {width}");
        test.keys("r");
        test.cx.simulate_input("half a tho");
        test.keys("escape");
        test.pass();
        let reply = test.cx.debug_bounds("answer-deck-reply");
        let reply = reply.unwrap_or_else(|| panic!("reply"));
        let at = reply.origin + point(px(12.), reply.size.height / 2.);
        test.tap(at);
        test.tap(at);
        assert_eq!(test.held(), 0, "Reply at {width}");
        // And nothing is lost of it.
        assert_eq!(test.field(), "half a tho");
    }
}

/// A press that was called off is not found by the next lift, and one that
/// began before the card was old enough never counts.
#[gpui::test]
fn a_press_that_was_called_off_stays_off(cx: &mut TestAppContext) {
    let mut test = two(cx);
    let (yes, away) = (
        test.center("answer-deck-choice-1"),
        test.center("answer-deck-evidence"),
    );
    let none = Modifiers::none();
    test.cx.simulate_mouse_down(yes, MouseButton::Left, none);
    test.cx.simulate_mouse_up(away, MouseButton::Left, none);
    test.cx.simulate_mouse_down(away, MouseButton::Left, none);
    test.cx.simulate_mouse_up(yes, MouseButton::Left, none);
    test.cx.run_until_parked();
    assert_eq!(test.held(), 0);
    let mut odd = permission(3, "ls");
    odd["v"] = 9.into();
    test.slot(3, Value::Null);
    test.slot(4, Value::Null);
    test.slot(5, odd);
    test.wait("the odd card alone", |this| {
        let front = this.shell.deck.deck.front();
        let ended = front.is_some_and(|front| front.standing != Standing::Live);
        // Not the second card, which can be read as gone a moment later.
        let odd = |item: &Item| matches!(item.content, Content::Unreadable { .. });
        ended && this.shell.deck.deck.items().all(odd) && this.answer_deck_waiting() == 1
    });
    test.pass();
    test.keys("enter");
    let early = test.center("answer-deck-dismiss");
    test.finger(Started, early);
    test.pass();
    test.finger(Ended, early);
    assert_eq!(test.read(|this| this.answer_deck_waiting()), 1);
    test.tap(early);
    assert_eq!(test.read(|this| this.answer_deck_waiting()), 0);
}

/// What began on the deck goes nowhere when a key closes it.
#[gpui::test]
fn what_began_on_the_deck_ends_there(cx: &mut TestAppContext) {
    const MOUSE: &str = "\u{1b}[?1000h\u{1b}[?1006h";
    const OTHER_SCREEN: &str = "\u{1b}[?1049h";
    let app = |this: &Smoke| {
        let sheets = (this.settings_modal, this.hosts_sheet_modal());
        (sheets, this.actions.board_hidden, this.answer_deck_open())
    };
    for mode in [MOUSE, OTHER_SCREEN] {
        let mut test = two(cx);
        test.resize(1366., 1024.);
        test.terminal(mode);
        test.open();
        test.pass();
        let at = test.center("answer-deck-evidence");
        let down = |by: f32| at + point(px(0.), px(by));
        test.finger(Started, at);
        test.finger(Moved, down(30.));
        test.finger(Moved, down(60.));
        test.keys("escape");
        test.terminal("");
        test.finger(Moved, down(200.));
        test.finger(Ended, down(200.));
        // It coasts.
        for _ in 0..3 {
            test.cx.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(60.))),
                modifiers: Modifiers::none(),
                touch_phase: Moved,
                source: ScrollSource::Touch,
            });
        }
        assert_eq!(test.wired(), Vec::<String>::new());
        // A finger that only rested presses none of the app's own buttons.
        for (x, y) in [(30., 20.), (30., 940.), (100., 1000.)] {
            test.open();
            test.pass();
            test.finger(Started, point(px(x), px(y)));
            test.keys("escape");
            let before = test.read(app);
            test.finger(Ended, point(px(x), px(y)));
            assert_eq!(test.read(app), before, "{x} {y}");
        }
        // The next pan is the terminal's.
        clock::pass(READ);
        test.terminal("");
        test.finger(Started, at);
        test.finger(Moved, down(30.));
        test.finger(Moved, down(200.));
        assert!(!test.wired().is_empty());
        test.finger(Ended, down(200.));
    }
}

/// A card that comes under a sheet was not seen: neither it nor its lines.
#[gpui::test]
fn what_a_sheet_covers_was_not_seen(cx: &mut TestAppContext) {
    let mut test = connected(cx, "default", &[]);
    test.open();
    test.resize(1366., 1024.);
    test.cx.update(|window, _| window.activate_window());
    test.view
        .update(test.cx, |this, _| this.actions.herdr_prefix = true);
    test.keys("cmd-,");
    assert!(test.read(|this| this.settings_modal), "over the deck");
    test.slot(4, permission(2, "make"));
    test.wait("the card", |this| this.answer_deck_waiting() == 1);
    test.pass();
    assert_eq!(test.read(|this| this.shell.deck.deck.unseen()), (1, 1));
    test.keys("escape 1");
    assert!(!test.read(|this| this.settings_modal));
    assert_eq!(test.held(), 0);
    test.pass();
    assert_eq!(test.read(|this| this.shell.deck.deck.unseen()), (0, 1));
    test.keys("1");
    assert_eq!(test.held(), 1);
}

/// The reply key opens no field, and the owner writes on: none of it is a
/// press, and none of it reaches a terminal.
#[gpui::test]
fn words_without_a_field_go_nowhere(cx: &mut TestAppContext) {
    for case in ["ended", "checking", "without choices"] {
        let value = with_card(&permission(2, "make"), |card| {
            card["terminal"] = "t1".into();
            if case == "without choices" {
                card["choices"] = json!([]);
            }
        });
        let other = (4, permission(3, "ls"));
        let mut test = connected(cx, "default", &[(3, value), other]);
        test.terminal("");
        test.open_with(2);
        if case == "ended" {
            test.slot(3, settled(2, "superseded", None));
            test.wait("the end", |this| {
                let front = this.shell.deck.deck.front();
                front.is_some_and(|front| front.standing != Standing::Live)
            });
        }
        if case == "checking" {
            test.view.update(test.cx, |this, cx| {
                this.shell.deck.deck.read(HOST, Default::default());
                this.sync_deck(clock::now(), cx);
            });
        }
        test.keys("r");
        let hint = test.read(|this| {
            let visit = this.shell.deck.visit.as_ref();
            visit.and_then(|visit| visit.hint.clone())
        });
        assert!(hint.is_some(), "{case}: it says why");
        test.pass();
        test.cx.simulate_input("x test it first 1 3");
        test.keys("enter");
        assert!(test.read(|this| this.answer_deck_open()), "{case}");
        assert_eq!(test.held(), 0, "{case}");
        assert_eq!(test.wired(), Vec::<String>::new(), "{case}");
        // Escape ends that, and not the deck.
        test.keys("escape");
        assert!(test.read(|this| this.answer_deck_open()), "{case}");
        test.keys("right");
        assert!(!test.read(|this| {
            let visit = this.shell.deck.visit.as_ref();
            visit.is_some_and(|visit| visit.deaf_until.is_some())
        }));
    }
}

/// The terminal of the card cannot be shown: the deck stays and says so, and
/// the terminal that was shown before gets no key.
#[gpui::test]
fn a_terminal_that_cannot_be_shown_leaves_the_deck(cx: &mut TestAppContext) {
    for case in ["gone", "busy"] {
        let value = with_card(&permission(2, "make"), |card| {
            card["terminal"] = "t9".into();
            if case == "busy" {
                card["session"] = "space-9".into();
            }
        });
        let mut test = connected(cx, "default", &[(3, value)]);
        test.terminal("");
        test.view.update(test.cx, |this, _| {
            this.setup.busy = case == "busy";
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("core"));
            core.statuses_mailbox().publish(vec![hosts::blocked("t1")]);
        });
        test.open_with(1);
        test.keys("cmd-o 1 enter");
        test.wait("a poll", |_| true);
        test.cx.run_until_parked();
        assert!(test.read(|this| this.answer_deck_open()), "{case}");
        assert!(test.drawn("answer-deck-hint"), "{case}");
        test.keys("t 2 y");
        assert_eq!(test.wired(), Vec::<String>::new(), "{case}");
    }
}

/// Another terminal of the space that is shown: keys wait until it has the
/// focus there.
#[gpui::test]
fn keys_go_to_the_terminal_that_was_asked_for(cx: &mut TestAppContext) {
    let value = with_card(&permission(2, "make"), |card| {
        card["terminal"] = "t2".into()
    });
    let mut test = connected(cx, "default", &[(3, value)]);
    test.terminal("");
    test.open_with(1);
    test.keys("cmd-o");
    test.cx.simulate_input("1");
    test.wait("the terminal", |this| !this.answer_deck_open());
    let focused = test.read(|this| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone())
    });
    assert_eq!(focused.as_deref(), Some("t2"));
    assert_eq!(test.wired(), Vec::<String>::new());
}

/// Two quick taps on Close press nothing below it.
#[gpui::test]
fn a_double_tap_on_close_only_closes(cx: &mut TestAppContext) {
    let app = |this: &Smoke| (this.actions.board_hidden, this.new_space_open());
    for (width, height) in [(1366., 1024.), (834., 1194.), (375., 700.)] {
        let mut test = two(cx);
        test.resize(width, height);
        let at = test.center("answer-deck-close");
        let before = test.read(app);
        test.tap(at);
        assert!(!test.read(|this| this.answer_deck_open()));
        test.tap(at);
        assert_eq!(test.read(app), before, "{width}");
    }
}

/// A scroll of the trackpad that began on the deck coasts on into nothing,
/// and so does a wheel that is being turned.
#[gpui::test]
fn a_trackpad_scroll_ends_with_the_deck(cx: &mut TestAppContext) {
    for key in ["escape", "cmd-j"] {
        let mut test = two(cx);
        test.resize(1366., 1024.);
        test.terminal("\u{1b}[?1049h");
        test.open();
        test.pass();
        let at = test.center("answer-deck-evidence");
        let scroll = |test: &mut Test<'_>, phase, delta| {
            test.cx.simulate_event(ScrollEvent {
                position: at,
                delta,
                modifiers: Modifiers::none(),
                touch_phase: phase,
                source: ScrollSource::Pointer,
            });
            test.cx.run_until_parked();
        };
        let pixels = ScrollDelta::Pixels(point(px(0.), px(60.)));
        let notch = ScrollDelta::Lines(point(0., 3.));
        scroll(&mut test, Started, pixels);
        scroll(&mut test, Moved, notch);
        test.keys(key);
        test.terminal("");
        scroll(&mut test, Moved, notch);
        for phase in [Moved, Moved, Ended] {
            scroll(&mut test, phase, pixels);
        }
        assert_eq!(test.wired(), Vec::<String>::new(), "{key}");
        // A new one is the terminal's.
        clock::pass(READ);
        test.terminal("");
        scroll(&mut test, Started, pixels);
        scroll(&mut test, Moved, pixels);
        assert!(!test.wired().is_empty(), "{key}");
    }
}

/// One Escape too many does not stop the agent in the terminal below.
#[gpui::test]
fn the_key_after_the_closing_escape_was_meant_for_the_deck(cx: &mut TestAppContext) {
    let mut test = two(cx);
    test.terminal("");
    test.open();
    test.pass();
    test.keys("r");
    for _ in 0..4 {
        test.keys("escape");
        clock::pass(Duration::from_millis(150));
    }
    test.keys("3");
    assert!(!test.read(|this| this.answer_deck_open()));
    assert_eq!(test.wired(), Vec::<String>::new());
    // Later keys are the terminal's, and so is the first one after another
    // way to close. The deck can be opened again at once.
    test.terminal("");
    test.keys("escape");
    assert_eq!(test.wired(), ["\u{1b}"]);
    test.keys("cmd-j");
    assert!(test.read(|this| this.answer_deck_open()));
    test.keys("escape cmd-j");
    assert!(test.read(|this| this.answer_deck_open()), "at once");
    test.keys("cmd-j");
    test.terminal("");
    test.keys("escape");
    assert_eq!(test.wired(), ["\u{1b}"]);
}

/// The armed choice goes away by itself just before Escape takes it back:
/// that is what Escape does then, and the deck stays.
#[gpui::test]
fn escape_after_an_armed_choice_went_away_closes_nothing(cx: &mut TestAppContext) {
    let value = permission(1, "rm -rf build");
    let mut test = connected(cx, "default", &[(3, value.clone())]);
    test.open_with(1);
    test.slowly("1");
    assert!(test.read(|this| this.shell.deck.deck.armed(clock::now()).is_some()));
    let made = recommend(&value, "stop", "low");
    test.host
        .doc()
        .set_named(&crate::ask::recommendation_name(3), made);
    test.wait("the suggestion", |this| {
        this.shell.deck.deck.armed(clock::now()).is_none()
    });
    test.keys("escape");
    assert!(test.read(|this| this.answer_deck_open()));
    test.pass();
    test.keys("escape");
    assert!(!test.read(|this| this.answer_deck_open()));
}

/// The terminal comes just as the owner takes the opening back.
#[gpui::test]
fn the_escape_that_comes_with_the_terminal_reaches_nobody(cx: &mut TestAppContext) {
    for late in [0, 250] {
        let value = with_card(&permission(2, "make"), |card| {
            card["terminal"] = "t2".into()
        });
        let mut test = connected(cx, "default", &[(3, value)]);
        test.terminal("");
        test.open_with(1);
        test.keys("cmd-o");
        test.wait_still("the terminal", |this| !this.answer_deck_open());
        clock::pass(Duration::from_millis(late));
        test.keys("escape 1");
        assert_eq!(test.wired(), Vec::<String>::new(), "{late}");
        test.keys("1");
        assert_eq!(test.wired(), ["1"], "{late}: it is his terminal now");
    }
}

/// A second step that ran out while he thought: the first Escape means it,
/// however long that is ago, and says that nothing waits for it.
#[gpui::test]
fn escape_long_after_an_armed_choice_ran_out_closes_nothing(cx: &mut TestAppContext) {
    let value = permission(1, "rm -rf build");
    let made = recommend(&value, "stop", "low");
    let mut test = connected(cx, "default", &[(3, value)]);
    test.terminal("");
    test.open_with(1);
    test.recommend(3, made);
    test.keys("1");
    test.rest(crate::ask::deck::press::ARMED.as_secs() * 1000 + 700);
    assert!(test.read(|this| this.shell.deck.deck.armed(clock::now()).is_none()));
    test.keys("escape");
    assert!(test.read(|this| this.answer_deck_open()));
    assert!(test.says().is_some_and(|hint| hint.contains("Escape")));
    test.rest(500);
    // Return is still no suggestion, and 3 is for the card.
    test.keys("enter");
    assert_eq!(test.held(), 0);
    test.rest(450);
    test.keys("3");
    assert_eq!((test.held(), test.wired()), (1, Vec::new()));
    test.keys("escape");
    assert!(!test.read(|this| this.answer_deck_open()));
}

/// The next flick of the same hand, and fingers that stop the coast.
#[gpui::test]
fn a_scroll_that_begins_right_after_the_close_ends_there(cx: &mut TestAppContext) {
    for notch in [false, true] {
        let mut test = two(cx);
        test.resize(1366., 1024.);
        test.terminal("\u{1b}[?1049h");
        test.open();
        test.pass();
        let at = test.center("answer-deck-evidence");
        let flick = |test: &mut Test<'_>| {
            for phase in [Started, Moved, Moved, Ended] {
                test.cx.simulate_event(ScrollEvent {
                    position: at,
                    delta: if notch {
                        ScrollDelta::Lines(point(0., 3.))
                    } else {
                        ScrollDelta::Pixels(point(px(0.), px(60.)))
                    },
                    modifiers: Modifiers::none(),
                    touch_phase: if notch { Moved } else { phase },
                    source: ScrollSource::Pointer,
                });
                test.cx.run_until_parked();
            }
        };
        test.keys("escape");
        clock::pass(Duration::from_millis(100));
        flick(&mut test);
        assert_eq!(test.wired(), Vec::<String>::new(), "{notch}");
        flick(&mut test);
        assert!(!test.wired().is_empty(), "{notch}: a later one is its own");
    }
}

/// A phrase typed on over the closing Escape: the key that the pause holds
/// back takes the next ones with it.
#[gpui::test]
fn a_phrase_behind_the_closing_escape_reaches_nobody(cx: &mut TestAppContext) {
    for keys in ["1 enter", "3 enter", "1 1 enter"] {
        for pace in [120, 210, 300, 390] {
            let mut test = two(cx);
            test.terminal("");
            test.open();
            test.pass();
            test.keys("escape");
            for key in keys.split(' ') {
                test.rest(pace);
                test.keys(key);
            }
            assert_eq!(test.wired(), Vec::<String>::new(), "{keys} {pace}");
            // After a rest the keys are the terminal's.
            test.rest(401);
            test.keys("1");
            assert_eq!(test.wired(), ["1"], "{keys} {pace}");
        }
    }
}

/// With Japanese input on, UIKit gives a printable key to the IME, unless the
/// terminal's text input handler wants it as a key. In the pause it does: an
/// IME's text would go past it.
#[gpui::test]
fn no_key_goes_to_the_ime_in_the_pause(cx: &mut TestAppContext) {
    let mut test = two(cx);
    test.terminal("");
    let to_the_ime = |test: &mut Test<'_>| {
        let view = test.view.clone();
        // UIKit's receipt ends the fence that the closing deck put up.
        view.update(test.cx, |this, _| {
            let revision = this.terminal.input.retirement_revision();
            this.terminal.input.acknowledge_retirement(revision);
        });
        test.cx.update(|window, cx| {
            let bounds = gpui::Bounds::new(point(px(0.), px(0.)), size(px(100.), px(100.)));
            let handler = crate::actions::herdr_keys::TerminalInputHandler::new(bounds, view);
            let mut handler: Box<dyn gpui::InputHandler> = Box::new(handler);
            handler.prefers_ime_for_printable_keys(window, cx)
        })
    };
    test.open();
    test.keys("cmd-j");
    assert!(to_the_ime(&mut test), "as ever");
    test.keys("cmd-j");
    test.pass();
    test.keys("escape");
    for _ in 0..3 {
        test.rest(250);
        assert!(!to_the_ime(&mut test));
        // It comes as a key, and begins the pause again.
        test.keys("1");
    }
    test.rest(401);
    assert!(to_the_ime(&mut test));
    assert_eq!(test.wired(), Vec::<String>::new());
}
