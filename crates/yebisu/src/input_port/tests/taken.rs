//! Which keys UIKit gets once the app had them. herdr-uikit hands a press on
//! to UIKit unless the window says that it is dealt with
//! (`DispatchEventResult::propagate`), and UIKit types, deletes or breaks the
//! line for each one it gets: the person would have it twice.
use super::{
    past::open,
    support::{Desk, keys_down, keystroke, popup, repeat_counts, terminal},
};
use crate::{
    edit_menu::EditAction,
    input_port::{Surface, handler::RootInputHandler, native::View},
    input_target::Until,
    shell::{key_band::Action, search::Dismissal},
    terminal_links::{
        Refusal,
        touch::{Card, Proof},
    },
};
use gpui::{
    Bounds, EntityInputHandler as _, InputHandler as _, KeyDownEvent, KeyUpEvent, Keystroke,
    PlatformInput, TestAppContext, point, px,
};
use std::{
    cell::Cell,
    sync::{Arc, PoisonError},
    time::Instant,
};

/// Who makes the key: a hardware keyboard, whose presses herdr-uikit counts,
/// or UIKit itself for the software keyboard, a control letter or a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Keyboard,
    Glass,
}

fn uikit_view(desk: &mut Desk<'_>, by: By, keyed: usize) {
    if by == By::Keyboard {
        return keys_down(&desk.view, desk.cx, keyed);
    }
    desk.view.update(desk.cx, |this, _| {
        this.shell.fit.hardware_keyboard_attached = false;
        this.input_port.view = Some(View {
            responder: true,
            keyed: 0,
            complete: true,
        });
    });
}

fn down(desk: &mut Desk<'_>, keystroke: &Keystroke, is_held: bool) -> bool {
    let event = PlatformInput::KeyDown(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held,
        prefer_character_input: false,
    });
    let result = desk
        .cx
        .update(|window, cx| window.dispatch_event(event, cx));
    assert_eq!(
        result.default_prevented, !result.propagate,
        "{}: said in two ways",
        keystroke.key
    );
    result.propagate
}

fn up(desk: &mut Desk<'_>, keystroke: &Keystroke) {
    let event = PlatformInput::KeyUp(KeyUpEvent {
        keystroke: keystroke.clone(),
    });
    desk.cx
        .update(|window, cx| window.dispatch_event(event, cx));
    desk.cx.run_until_parked();
}

/// A press, its repeat on a keyboard, and the release. Whether UIKit gets the
/// press, and whether it gets the repeat.
fn offer(desk: &mut Desk<'_>, by: By, keystroke: &Keystroke) -> [bool; 2] {
    uikit_view(desk, by, 1);
    let press = down(desk, keystroke, false);
    let repeat = by == By::Keyboard && down(desk, keystroke, true);
    repeat_counts(desk.cx);
    uikit_view(desk, by, 0);
    up(desk, keystroke);
    [press, repeat]
}

thread_local! {
    /// The answer that the last switch waits for.
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

/// Ends all that `STATES` begins, and has UIKit say what it still has: a sheet
/// comes and goes.
fn home(desk: &mut Desk<'_>) {
    uikit_view(desk, By::Keyboard, 0);
    desk.update(|this, window, cx| {
        this.input_port.core.clear_latch();
        this.input_port.command = None;
        this.actions.herdr_prefix = false;
        this.terminal.reconnect.suspended = false;
        this.terminal.url_actions.card = None;
        this.close_palette(window, cx);
        this.close_forward_sheet(window, cx);
        this.close_new_space(window, cx);
        this.hosts_close(cx);
        this.close_search(Dismissal::Escape, window, cx);
        let asked = ASKED.get();
        let inbox = this.terminal.link.inbox.clone();
        let mut behind = inbox.lock().unwrap_or_else(PoisonError::into_inner);
        for live in [&mut this.terminal.live, &mut behind] {
            popup(live, None);
            live.core.answered = asked;
            live.core.led = Arc::new(vec![(asked, "w1:p1".into())]);
        }
        drop(behind);
        this.poll_input_transport(Instant::now(), cx);
        this.replace_and_mark_text_in_range(None, "", None, window, cx);
        this.begin_settings_modal(window, cx);
    });
    desk.update(|this, window, cx| this.end_settings_modal(window, cx));
    desk.update(|this, _, _| {
        assert_eq!(this.top_surface(), None);
        assert!(
            this.typing_is_live() && !this.typing_waits(),
            "{:?}",
            this.shown_terminal().dest
        );
    });
}

type State = (&'static str, fn(&mut Desk<'_>));

/// Where the cursor can be, or what can be going on, as a key goes down.
const STATES: [State; 15] = [
    ("at the terminal", |_| {}),
    ("in a popup", |desk| {
        desk.both(|live| popup(live, Some("popup-1")));
    }),
    ("without a connection", |desk| {
        desk.update(|this, _, _| this.terminal.reconnect.suspended = true);
    }),
    ("during a switch", |desk| {
        desk.update(|this, _, cx| {
            let asked = ASKED.get() + 1;
            ASKED.set(asked);
            this.terminal
                .switch
                .ask(Until::Command(asked), Instant::now());
            this.sync_input(None, cx);
        });
    }),
    ("with Settings", |desk| {
        desk.update(|this, _, _| this.settings_page = crate::settings_pages::Page::General);
        open(desk, Surface::Settings);
    }),
    ("with Hosts", |desk| open(desk, Surface::Hosts)),
    ("with New space", |desk| open(desk, Surface::NewSpace)),
    ("in the search", |desk| open(desk, Surface::Search)),
    ("in the palette", |desk| {
        open(desk, Surface::Palette);
        desk.insert("zzz"); // no command, for Return to run
    }),
    ("in Add host", |desk| open(desk, Surface::AddHost)),
    ("in a field for digits", |desk| open(desk, Surface::Forward)),
    ("behind a latch", |desk| {
        desk.update(|this, window, cx| {
            this.press_key_band(Action::Control, window, cx);
            assert!(!this.input_port.core.latch().is_empty());
        });
    }),
    ("behind a prefix", |desk| {
        desk.update(|this, _, _| this.actions.herdr_prefix = true);
        let keystroke = keystroke("ctrl-b");
        assert_eq!(offer(desk, By::Keyboard, &keystroke), [false; 2]);
        assert!(desk.update(|this, _, _| this.actions.host_keys.armed()));
    }),
    ("behind a dead key", |desk| desk.dead_key("´")),
    ("with a link's card", |desk| {
        desk.update(|this, _, _| {
            let at = this.terminal.geometry.grid.origin + point(px(1.), px(1.));
            let context = this.url_card_context(at);
            this.terminal.url_actions.card = Some(Card {
                token: 1,
                held: false,
                proof: Proof::Refused(Refusal::Malformed),
                label: None,
                destination: None,
                context: context.unwrap_or_else(|| panic!("no frame")),
            });
        });
    }),
];

#[gpui::test]
fn uikit_gets_no_key_the_app_has_taken_wherever_the_cursor_is(cx: &mut TestAppContext) {
    /// Each kind of key is tried where a key can go, and some of them in
    /// every other state.
    const KINDS: [&str; 10] = [
        "a",
        "'",
        "space",
        "enter",
        "escape",
        "backspace",
        "left",
        "f5",
        "ctrl-c",
        "cmd-,",
    ];
    const SOME: [&str; 3] = ["a", "enter", "escape"];
    const MADE: [&str; 2] = ["enter", "backspace"];
    let mut desk = terminal(cx);
    for (place, prepare) in STATES {
        let all = ["at the terminal", "with Settings", "in the search"];
        let pressed = if all.contains(&place) {
            &KINDS[..]
        } else {
            &SOME
        };
        for (by, keys) in [(By::Keyboard, pressed), (By::Glass, &MADE)] {
            for key in keys {
                home(&mut desk);
                prepare(&mut desk);
                let gets = offer(&mut desk, by, &keystroke(key));
                assert_eq!(gets, [false; 2], "{key} {place}, by {by:?}");
            }
        }
    }
}

/// A composition has the keys that an input source knows, and the app those
/// that are never for one. Behind a letter that is on its way the app keeps
/// Return and Escape as well: UIKit would lose the letter.
#[gpui::test]
fn the_input_source_gets_its_own_keys_and_no_other(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    for surface in [None, Some(Surface::Search)] {
        for (key, its_own) in [
            ("a", true),
            ("enter", true),
            ("escape", true),
            ("backspace", true),
            ("left", true),
            ("tab", true),
            ("cmd-v", false),
            ("cmd-,", false),
            ("ctrl-c", surface.is_some()),
        ] {
            home(&mut desk);
            if let Some(surface) = surface {
                open(&mut desk, surface);
            }
            desk.mark("か");
            let gets = offer(&mut desk, By::Keyboard, &keystroke(key));
            // Its repeats come from the app's side, which has this key not.
            assert_eq!(gets, [its_own, false], "{key} at {surface:?}");
        }
        for key in ["enter", "escape", "cmd-,"] {
            home(&mut desk);
            if let Some(surface) = surface {
                open(&mut desk, surface);
            }
            desk.mark("か");
            uikit_view(&mut desk, By::Keyboard, 1);
            desk.press_for_uikit();
            uikit_view(&mut desk, By::Keyboard, 2);
            desk.uikit_holds("かな");
            let gets = down(&mut desk, &keystroke(key), false);
            assert!(!gets, "{key} behind a letter at {surface:?}");
            uikit_view(&mut desk, By::Keyboard, 0);
            up(&mut desk, &keystroke(key));
        }
    }
}

/// On a Mac UIKit puts the accents on letters, so it gets a key that some
/// layout holds back, and the letter behind it. Nothing else.
#[gpui::test]
fn on_a_mac_uikit_gets_what_can_be_an_accent_and_no_other(cx: &mut TestAppContext) {
    const OTHERS: [&str; 6] = ["a", "space", "enter", "left", "ctrl-c", "escape"];
    let mut desk = terminal(cx);
    uikit_view(&mut desk, By::Keyboard, 0);
    desk.update(|this, _, _| this.on_mac = true);
    desk.frames();
    for _ in 0..2 {
        for key in OTHERS {
            let gets = offer(&mut desk, By::Keyboard, &keystroke(key));
            assert_eq!(gets, [false; 2], "{key}");
        }
        for key in ["'", "e"] {
            let gets = offer(&mut desk, By::Keyboard, &keystroke(key));
            assert_eq!(gets, [true, false], "{key}");
        }
        desk.insert("é");
    }
    desk.press("a");
    let typed: Vec<String> = desk.received();
    let accents = typed.iter().filter(|event| *event == "w1:p1:é").count();
    assert_eq!(accents, 2, "{typed:?}");
    assert!(!typed.contains(&"w1:p1:'".into()), "{typed:?}");
}

/// Copy, Cut, Paste and Select All of UIKit's own menu come as key presses.
/// UIKit does the command itself if the app did not take the key.
#[gpui::test]
fn uikit_gets_no_command_of_its_menu_back(cx: &mut TestAppContext) {
    const COMMANDS: [(EditAction, &str); 4] = [
        (EditAction::Copy, "cmd-c"),
        (EditAction::Cut, "cmd-x"),
        (EditAction::Paste, "cmd-v"),
        (EditAction::SelectAll, "cmd-a"),
    ];
    let mut desk = terminal(cx);
    for (action, key) in COMMANDS {
        for (place, prepare) in STATES {
            let text = ["at the terminal", "in the search"].contains(&place);
            for composing in [false, true].into_iter().take(1 + usize::from(text)) {
                home(&mut desk);
                prepare(&mut desk);
                if composing {
                    desk.mark("か");
                }
                desk.update(|this, _, _| this.input_port.command = Some(action));
                let gets = offer(&mut desk, By::Glass, &keystroke(key));
                assert_eq!(gets, [false; 2], "{action:?} {place}, {composing}");
            }
        }
    }
}

/// herdr-uikit asks where a letter goes as an input source composes. Where the
/// app needs the key itself UIKit must not have it first: nothing would take
/// it back.
#[gpui::test]
fn an_input_source_is_offered_letters_only_where_text_goes(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    for (place, prepare) in STATES {
        home(&mut desk);
        prepare(&mut desk);
        uikit_view(&mut desk, By::Keyboard, 1);
        let view = desk.view.clone();
        let first = desk.cx.update(|window, cx| {
            let mut handler = RootInputHandler::new(Bounds::default(), view);
            handler.prefers_ime_for_printable_keys(window, cx)
        });
        let text = ![
            "without a connection",
            "with Settings",
            "with Hosts",
            "with New space",
            "in a field for digits",
            "behind a prefix",
        ]
        .contains(&place);
        assert_eq!(first, text, "{place}");
        if !first {
            assert!(!down(&mut desk, &keystroke("a"), false), "{place}");
        }
        uikit_view(&mut desk, By::Keyboard, 0);
        up(&mut desk, &keystroke("a"));
    }
}

/// UIKit makes Return and Delete of its software keyboard itself. No release of a keyboard ends them, so the app says that they are
/// over as it had them: a program that asked for releases has this one before
/// what comes next, and not in front of the next Return.
#[gpui::test]
fn a_key_that_no_keyboard_holds_is_over_at_once(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.both(|live| live.keyboard_report_all = true);
    for attached in [false, true] {
        uikit_view(&mut desk, By::Glass, 0);
        desk.update(|this, _, _| this.shell.fit.hardware_keyboard_attached = attached);
        for (key, name) in [("enter", "Enter"), ("backspace", "Backspace")] {
            let view = desk.view.clone();
            let keystroke = keystroke(key);
            desk.cx.update(|window, cx| {
                let event = PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                window.dispatch_event(event, cx);
                // In the same turn, before a frame.
                view.update(cx, |this, cx| {
                    this.replace_text_in_range(None, "b", window, cx);
                });
            });
            up(&mut desk, &keystroke);
            assert_eq!(
                desk.received(),
                [name, &format!("{name}^"), "b"].map(|event| format!("w1:p1:{event}")),
                "attached: {attached}"
            );
        }
    }
}
