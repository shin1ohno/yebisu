//! What the record must not say: a name or a text of the owner's hosts, or
//! that yebisu did right when it did not.
use super::{
    keys::{Press, pretend},
    rig::{FIELD, Rig, h1, key},
    *,
};
use crate::{
    shell::{
        key_band::{Action, bar::Placement},
        search::{SearchEvent, tests as search},
        sidebar::long_press::PressedRow,
    },
    terminal_view::TerminalView,
};
use gpui::{EntityInputHandler, TestAppContext, point, px, size};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use yebisu_check::event::{KeyPhase, LinkState, Origin, Outcome};

const REAL: &str = "me@harbor.example";

fn chords(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Key { chord, .. } => Some(chord.as_str()),
            _ => None,
        })
        .collect()
}

fn fact(events: &[Event], name: &str) -> Option<Value> {
    events.iter().rev().find_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    })
}

/// The palette finds saved hosts too, and a name comes letter by letter, from
/// a hardware keyboard as a key and as text.
#[gpui::test]
fn a_saved_hosts_name_is_not_spelled_out(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.view
        .update(rig.cx, |this, _| this.setup.hosts = vec![REAL.into()]);
    rig.down("cmd-shift-p", false);
    rig.frame();
    rig.events();
    let session = rig.view.update(rig.cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        session.map(|session| session.field.clone())
    });
    let field = session.unwrap_or_else(|| panic!("the palette is closed"));
    let mut spell = |keys: &[(&'static str, bool)]| {
        for (letter, seen) in keys {
            if *seen {
                rig.down(letter, false);
            }
            rig.cx.update(|window, cx| {
                field.update(cx, |field, cx| {
                    field.replace_text_in_range(None, letter, window, cx);
                });
            });
            // Under a Japanese input source only the release is heard.
            rig.up(letter);
            rig.frame();
        }
        rig.events()
    };
    let word: Vec<_> = ["h", "a", "r", "b", "o", "r"].map(|c| (c, true)).to_vec();
    let events = spell(&word);
    assert_eq!(chords(&events), ["h", "h", "a", "a"]);
    let commits = events
        .iter()
        .filter(|event| matches!(event, Event::Commit { .. }));
    assert_eq!(commits.count(), 2, "{events:?}");
    assert_eq!(fact(&events, "palette.query"), Some("withheld".into()));
    let events = spell(&["-", "x"].map(|c| (c, false)));
    assert_eq!(chords(&events), [""; 0], "{events:?}");
}

/// The sidebar lists the real hosts beside a practice host's terminal.
#[gpui::test]
fn a_row_of_a_real_host_is_withheld_beside_a_practice_terminal(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let mut open = |host: String| {
        rig.ui(|this, _, cx| {
            let row = PressedRow::Space {
                host,
                id: "tax-return".into(),
                name: "Tax return".into(),
            };
            this.sidebar_long_press(row, point(px(40.), px(200.)));
            cx.notify();
        });
        rig.frame();
        rig.events()
    };
    let own = open(h1());
    assert_eq!(fact(&own, "row_menu_space"), Some("tax-return".into()));
    let real = open("me@other.example".into());
    assert_eq!(fact(&real, "row_menu_space"), Some("withheld".into()));
    rig.view.read_with(rig.cx, |this, _| {
        let menu = |host: &str| json!({"host": host, "pane": "tax\0t1"});
        let practice = menu(&h1());
        let mut facts = [("agent_menu", menu(REAL)), ("agent_menu", practice.clone())];
        state::withhold_others(this, &mut facts);
        assert_eq!(facts.map(|(_, value)| value), [json!("withheld"), practice]);
    });
}

/// Hidden Herdr 2 hosts go on publishing their spaces while a practice host is
/// on the screen.
#[gpui::test]
fn a_hidden_hosts_spaces_are_neither_recorded_nor_taken_for_the_shown_ones(
    cx: &mut TestAppContext,
) {
    use crate::core::{
        Session,
        herdr_doc_sync::{DocPlan, DocSource},
    };
    const SPACES: &str = include_str!("../../fixtures/herdr-app/two-spaces.json");
    let start = |terminal: &mut TerminalView, address: &str, document: &str| {
        let host = crate::core_mock::Host::default();
        host.set_live(&["t1", "t2", "t30"]);
        let document = serde_json::from_str(document);
        host.doc()
            .set_silent(document.unwrap_or_else(|e| panic!("fixture: {e}")));
        let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        terminal.reconnect.begin(address.into());
        let generation = terminal.link.reset_for_core();
        terminal.core_mode = true;
        terminal.open = true;
        let session = Session::start_doc(
            address.into(),
            generation,
            terminal.link.inbox.clone(),
            move || Ok(backend),
            None,
            crate::shell::single_pane::Mailbox::detached(),
            DocPlan {
                source: DocSource::Core,
                period: Duration::from_millis(20),
            },
        );
        terminal.core = Some(session.unwrap_or_else(|e| panic!("start: {e}")));
        host
    };
    let mut rig = Rig::new(cx, &h1());
    let mut hidden = TerminalView::default();
    let _hosts = rig.ui(|this, _, _| {
        this.select_host("h2@practice.invalid");
        let shown = start(&mut this.terminal, "h2@practice.invalid", SPACES);
        let secret = SPACES.replace("\"name\": \"", "\"name\": \"tax return ");
        assert_ne!(secret, SPACES);
        [shown, start(&mut hidden, REAL, &secret)]
    });
    let names = |document: &Value| -> Vec<String> {
        let spaces = document["spaces"].as_array().into_iter().flatten();
        spaces.map(|space| space["name"].to_string()).collect()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let published = |terminal: &TerminalView| {
        let (layout, document) = core::facts(terminal);
        !layout.is_null() && names(&document).len() == 2
    };
    let mut events = Vec::new();
    let recorded = |events: &[Event]| {
        fact(events, "herdr_doc.spaces").is_some_and(|spaces| spaces != json!([]))
            && fact(events, "core.panes") == Some(1.into())
    };
    while !(published(&hidden) && recorded(&events)) {
        assert!(Instant::now() < deadline, "no document: {events:?}");
        rig.frame();
        events.extend(rig.events());
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.frame();
    events.extend(rig.events());
    let (_, secret) = core::facts(&hidden);
    assert!(names(&secret).iter().all(|name| name.contains("tax")));
    let record = format!("{events:?}");
    assert!(!record.contains("tax"), "{record}");
    assert_eq!(fact(&events, "core.panes"), Some(1.into()), "{record}");
}

/// The bar's Alt turns a typed letter into a key, which is still what was
/// typed on that host.
#[gpui::test]
fn a_letter_under_the_bars_alt_is_text_of_its_host(cx: &mut TestAppContext) {
    let typed = |rig: &mut Rig, latch| {
        rig.ui(|this, _, _| this.shell.fit.keyboard_placement = Placement::Floating);
        rig.ui(|this, window, cx| this.press_key_band(latch, window, cx));
        rig.commit("q");
        let events = rig.acts();
        chords(&events).join(" ")
    };
    let mut rig = Rig::new(cx, REAL);
    rig.events();
    assert_eq!(typed(&mut rig, Action::Alt), "");
    assert_eq!(typed(&mut rig, Action::Control), "ctrl-q");
}

#[gpui::test]
fn a_letter_under_the_bars_alt_is_recorded_on_a_practice_host(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.ui(|this, _, _| this.shell.fit.keyboard_placement = Placement::Floating);
    rig.ui(|this, window, cx| this.press_key_band(Action::Alt, window, cx));
    rig.commit("q");
    let events = rig.acts();
    assert_eq!(chords(&events), ["alt-q"], "{events:?}");
}

/// yebisu keeps the marked text but selects another clause than UIKit did, or
/// a field keeps only a part of a commit.
#[test]
fn a_changed_clause_or_a_cut_commit_was_not_kept() {
    let _turn = tap::tests::turn();
    let tape = tap::Tape::start();
    let whose = || privacy::Whose {
        field: FIELD,
        target: Some("h1@practice.invalid"),
    };
    let text = "今日は日本語を";
    let set = |clause: std::ops::Range<usize>| {
        let before = crate::input::Input::default();
        marking(whose(), text, Some(&(3..6)), &before);
        let mut after = crate::input::Input::default();
        after.replace(None, text, true, Some(clause));
        marked(&after);
        let last = tape.take().pop().map(|(_, event)| event);
        matches!(last, Some(Event::Mark { accepted: true, .. }))
    };
    assert!(set(3..6));
    assert!(!set(4..7), "one character further");
    assert!(!set(0..7), "the whole text");
    let commit = |kept: &str| {
        let mut input = crate::input::Input::default();
        shows("80");
        typing(Field::Palette, "80", &input);
        input.replace(None, kept, false, None);
        typed(&input);
        let last = tape.take().pop().map(|(_, event)| event);
        matches!(last, Some(Event::Commit { accepted: true, .. }))
    };
    assert!(commit("80"));
    assert!(!commit("8"), "the field dropped a digit");
}

/// The bar's Control is spent with the bar's own key: what a hardware keyboard
/// types next is no key of the bar.
#[gpui::test]
fn a_latch_spent_on_the_bar_leaves_the_next_key_alone(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.ui(|this, _, _| this.shell.fit.keyboard_placement = Placement::Floating);
    for action in [Action::Control, Action::Text("|")] {
        rig.ui(|this, window, cx| this.press_key_band(action, window, cx));
    }
    rig.events();
    rig.down("up", false);
    assert_eq!(
        rig.acts(),
        [key(KeyPhase::Down, "up", Outcome::Terminal)],
        "Synthetic, as every key of a test"
    );
}

/// A quick hand lets go of Shift and presses the next letter before the app's
/// next poll. The ledger then holds as many presses as it did at the last one.
#[gpui::test]
fn a_key_right_after_a_released_modifier_is_still_a_hands(cx: &mut TestAppContext) {
    let ledger = |keyed| {
        pretend::set(Some(Press {
            keyed,
            fresh: true,
            ..Press::default()
        }));
    };
    let mut rig = Rig::new(cx, &h1());
    let modifiers = |rig: &mut Rig, shift| {
        rig.cx.simulate_event(gpui::ModifiersChangedEvent {
            modifiers: gpui::Modifiers {
                shift,
                ..gpui::Modifiers::default()
            },
            capslock: gpui::Capslock { on: false },
        });
    };
    ledger(0);
    pulse();
    rig.events();
    ledger(1);
    modifiers(&mut rig, true);
    ledger(2);
    rig.down("shift-k", false);
    // Shift goes up while the K is still down, and then the I goes down.
    ledger(1);
    modifiers(&mut rig, false);
    ledger(2);
    rig.down("i", false);
    let origins: Vec<Origin> = rig
        .acts()
        .iter()
        .filter_map(|event| match event {
            Event::Key { origin, .. } => Some(*origin),
            _ => None,
        })
        .collect();
    pretend::set(None);
    assert_eq!(origins, [Origin::Hardware; 2]);
}

/// The app zoom takes its key before any element hears whether it repeats. A
/// release iPadOS kept (the app switcher took it) must not make the next press
/// a repeat.
#[gpui::test]
fn a_new_press_after_a_lost_release_is_no_repeat(cx: &mut TestAppContext) {
    let ledger = |keyed| {
        pretend::set(Some(Press {
            keyed,
            fresh: true,
            ..Press::default()
        }));
    };
    let mut rig = Rig::new(cx, &h1());
    let mut press = |keyed, then| {
        ledger(keyed);
        rig.down("cmd-=", false);
        ledger(then);
        rig.frame();
        pulse();
        let event = rig
            .acts()
            .into_iter()
            .find(|e| matches!(e, Event::Key { .. }));
        match event {
            Some(Event::Key { phase, origin, .. }) => (phase, origin),
            event => panic!("no key: {event:?}"),
        }
    };
    ledger(0);
    pulse();
    assert_eq!(press(2, 2), (KeyPhase::Down, Origin::Hardware));
    assert_eq!(press(2, 0), (KeyPhase::Repeat, Origin::Hardware));
    assert_eq!(press(2, 0), (KeyPhase::Down, Origin::Hardware));
    pretend::set(None);
}

/// iPadOS wakes the app and its poll before it says that the app is back.
#[gpui::test]
fn the_time_in_the_background_is_no_stall(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let mut stalled = |phase| {
        pulse();
        rig.ui(|this, _, cx| this.lifecycle(phase, cx));
        pulse();
        rig.tape.take();
        std::thread::sleep(Duration::from_millis(120));
        pulse();
        let events = rig.tape.take().into_iter().map(|(_, event)| event);
        let stalls = events.filter_map(|event| match event {
            Event::Stall { ms } => Some(ms),
            _ => None,
        });
        stalls.max()
    };
    use gpui::AppLifecyclePhase as P;
    assert_eq!(stalled(P::Background), None);
    // The whole time between two polls: no frame took longer than that.
    assert!(stalled(P::Foreground).is_some_and(|ms| ms >= 120));
}

/// The search panel's field is UIKit's own: it takes text once UIKit made it
/// first responder, which can fail.
#[gpui::test]
fn a_native_field_takes_text_only_once_it_opened(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let view = rig.view.clone();
    let fake = search::install_fake(&view, rig.cx);
    rig.frame();
    rig.events();
    let focus = |rig: &mut Rig| {
        rig.frame();
        let events = rig.events().into_iter().rev();
        let mut last = events.filter_map(|event| match event {
            Event::Focus {
                field, takes_text, ..
            } => Some((field, takes_text)),
            _ => None,
        });
        last.next()
    };
    search::tap_magnifier(rig.cx);
    assert_eq!(focus(&mut rig), Some((Field::Search, false)));
    search::push(&fake, rig.cx, SearchEvent::Opened);
    assert_eq!(focus(&mut rig), Some((Field::Search, true)));
}

/// Another app's copy is seen within a moment, without asking iPadOS on every
/// frame.
#[gpui::test]
fn the_pasteboard_of_another_app_is_noticed_later(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.frame();
    rig.events();
    rig::wrote_pasteboard();
    let deadline = Instant::now() + Duration::from_secs(5);
    let change = loop {
        assert!(Instant::now() < deadline, "the copy was not noticed");
        rig.frame();
        let mut events = rig.events().into_iter();
        if let Some(Event::Clipboard { change, text, .. }) =
            events.find(|event| matches!(event, Event::Clipboard { .. }))
        {
            break (change, text);
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(change, (1, None));
}

/// A window too narrow for a pane draws no terminal, and its size is what the
/// gesture is about.
#[gpui::test]
fn a_window_without_room_for_the_terminal_still_has_a_size(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let widths = |rig: &mut Rig| -> Vec<f32> {
        let events = rig.events().into_iter();
        events
            .filter_map(|event| match event {
                Event::Geometry { width, .. } => Some(width),
                _ => None,
            })
            .collect()
    };
    rig.events();
    rig.cx.simulate_resize(size(px(150.), px(1000.)));
    rig.frame();
    rig.frame();
    assert!(
        rig.view
            .read_with(rig.cx, |this, _| { this.shell.fit.too_small.is_some() })
    );
    assert_eq!(widths(&mut rig), [150.]);
    rig.frame();
    assert_eq!(widths(&mut rig), [0.; 0], "unchanged");
}

/// A host that left the app has no connection any more.
#[gpui::test]
fn a_host_that_is_gone_is_disconnected(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let old = rig
        .view
        .update(rig.cx, |this, _| std::mem::take(&mut this.terminal));
    rig.frame();
    let links = |events: Vec<Event>| -> Vec<(String, LinkState)> {
        let links = events.into_iter().filter_map(|event| match event {
            Event::Link { host, state, .. } => Some((host, state)),
            _ => None,
        });
        links.collect()
    };
    let gone = [("h1".to_owned(), LinkState::Disconnected)];
    assert_eq!(links(rig.events()), gone);
    rig.frame();
    assert_eq!(links(rig.events()), [], "once");
    drop(old);
}
