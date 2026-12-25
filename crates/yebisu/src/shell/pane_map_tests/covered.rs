//! The pane map while something else is in front of it or the app is not on
//! the screen: it watches nothing then, and never shows another connection's
//! terminal.
use super::sheet_tests::{draw, focused, herdr2, tap};
use super::*;
use crate::{core_mock::Host, shell::search::tests::sent};
#[cfg(not(target_os = "ios"))]
use gpui::AppLifecyclePhase as Phase;
use gpui::{Entity, VisualTestContext};
use sheet::Shown;

const MAP: &str = "shell-tab-map-0";

/// The map of the first tab shows the second one, watched by an observer.
fn watching(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    tap(cx, MAP);
    tap(cx, "pane-map-tab-1");
    draw(view, cx);
    wait(view, cx, "the other tab's screen", |this| shows(this) == 1);
}

fn shows(this: &Smoke) -> usize {
    this.terminal
        .core
        .as_ref()
        .map_or(0, |core| core.previews().latest().screens.len())
}

/// The observers still attached.
fn observers(host: &Host) -> usize {
    let viewers = host.viewers();
    let mut attaches = viewers.attaches();
    attaches.retain(|viewer| viewer.observe && !viewers.detached(viewer.channel));
    attaches.len()
}

#[cfg(not(target_os = "ios"))]
fn lifecycle(view: &Entity<Smoke>, cx: &mut VisualTestContext, phase: Phase) {
    cx.update(|_, cx| view.update(cx, |this, cx| this.lifecycle(phase, cx)));
    draw(view, cx);
}

/// The links stay up for a while after the app left the screen. The previews
/// do not: they end at once and come back with the app.
#[cfg(not(target_os = "ios"))]
#[gpui::test]
fn the_map_watches_nothing_while_the_app_is_away(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 1200.);
    view.update(cx, |this, _| {
        this.grace.begin = crate::grace::seams::granted;
        this.grace.now = crate::grace::seams::now;
    });
    watching(&view, cx);
    lifecycle(&view, cx, Phase::Inactive);
    // The observer follows a new size by attaching again before it lets the
    // old one go, so there can be two for a moment.
    wait(&view, cx, "one observer", |this| {
        shows(this) == 1 && observers(&host) == 1
    });
    lifecycle(&view, cx, Phase::Background);
    assert!(
        view.read_with(cx, |this, _| this.terminal.core.is_some()),
        "the link is held"
    );
    wait(&view, cx, "the detach", |_| observers(&host) == 0);
    draw(&view, cx);
    assert_eq!(view.read_with(cx, |this, _| shows(this)), 0);
    lifecycle(&view, cx, Phase::Active);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    wait(&view, cx, "the screen again", |this| shows(this) == 1);
}

/// Settings opens over the map with its shortcut: the map ends, so nothing is
/// watched behind it and the terminal has the keys after it.
#[gpui::test]
fn settings_over_the_map_ends_it(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 1200.);
    watching(&view, cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.open_settings_from_shortcut(window, cx));
    });
    draw(&view, cx);
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    wait(&view, cx, "the detach", |_| observers(&host) == 0);
    cx.update(|window, cx| view.update(cx, |this, cx| this.end_settings_modal(window, cx)));
    draw(&view, cx);
    assert!(!view.read_with(cx, |this, _| this.input_modal()));
    cx.update(|window, cx| {
        assert!(view.read(cx).terminal_focus.is_focused(window));
    });
}

/// A link that ends under the map: the map goes, and a key typed once the
/// link is back reaches the terminal without a tap.
#[gpui::test]
fn the_terminal_has_the_keys_after_the_map_lost_its_link(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    draw(&view, cx);
    cx.simulate_keystrokes("cmd-shift-m");
    draw(&view, cx);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    view.update(cx, |this, _| this.terminal.live.connected = false);
    draw(&view, cx);
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    view.update(cx, |this, _| this.terminal.live.connected = true);
    draw(&view, cx);
    sent(&view, &receipts, cx);
    cx.simulate_keystrokes("x");
    assert!(!sent(&view, &receipts, cx).is_empty());
}

/// The person went to another host before the peek could open. An address
/// means another terminal there.
#[gpui::test]
fn a_peek_is_only_shown_on_the_connection_it_was_asked_on(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 1200.);
    view.update(cx, |this, _| {
        this.peek_soon("t2");
        this.terminal.link.generation += 1;
    });
    draw(&view, cx);
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    view.update(cx, |this, _| this.terminal.link.generation -= 1);
    draw(&view, cx);
    assert!(
        !view.read_with(cx, |this, _| this.pane_map_open()),
        "nor later"
    );
    view.update(cx, |this, _| this.peek_soon("t2"));
    draw(&view, cx);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
}

/// Without a finger: the arrow keys show the space's other tabs, a digit goes
/// to a pane, and Enter opens the terminal that is peeked at.
#[gpui::test]
fn the_map_can_be_used_with_the_keyboard_alone(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _, cx) = herdr2(cx, &host, 1200.);
    let tabs = view.read_with(cx, |this, _| {
        this.core_tabs()
            .into_iter()
            .map(|tab| (tab.id, tab.panes))
            .collect::<Vec<_>>()
    });
    assert_eq!(tabs.len(), 2);
    let shown = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            match &this.shell.pane_map.open.as_ref()?.shown {
                Shown::Tab(id) => Some(id.clone()),
                Shown::Peek(_) => None,
            }
        })
    };
    cx.simulate_keystrokes("cmd-shift-m");
    draw(&view, cx);
    assert_eq!(shown(cx).as_ref(), Some(&tabs[0].0));
    cx.simulate_keystrokes("left");
    assert_eq!(shown(cx).as_ref(), Some(&tabs[0].0), "the first tab");
    cx.simulate_keystrokes("right");
    assert_eq!(shown(cx).as_ref(), Some(&tabs[1].0));
    cx.simulate_keystrokes("right");
    assert_eq!(shown(cx).as_ref(), Some(&tabs[1].0), "the last tab");
    cx.simulate_keystrokes("1");
    wait(&view, cx, "the other tab's pane", |this| {
        focused(this) == tabs[1].1.first().cloned()
    });
    view.update(cx, |this, _| this.peek_soon(&tabs[0].1[0]));
    draw(&view, cx);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    cx.simulate_keystrokes("enter");
    assert!(!view.read_with(cx, |this, _| this.pane_map_open()));
    wait(&view, cx, "the peeked terminal", |this| {
        focused(this).as_ref() == Some(&tabs[0].1[0])
    });
}

/// One thing at a time has the keys: nothing asks to close under the map, and
/// no map opens over a question, whose Escape gives the terminal its keys.
#[gpui::test]
fn a_question_and_the_map_never_cover_each_other(cx: &mut TestAppContext) {
    use crate::shell::footer::keys::KeyOwner;
    use sheprd_commands::Command;
    let host = Host::default();
    let (view, second, cx) = herdr2(cx, &host, 1200.);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.simulate_keystrokes("cmd-shift-m");
    draw(&view, cx);
    let tabs = view.read_with(cx, |this, _| this.core_tabs().len());
    view.update(cx, |this, _| {
        assert_eq!(this.key_owner(), KeyOwner::PaneMap);
        for command in [Command::CloseTab, Command::ClosePane] {
            assert!(this.run_action(command).is_err(), "{command:?}");
        }
        let shown = this.close_shown();
        assert!(this.ask_close_terminal(shown, &second, "x", None).is_err());
        assert!(!this.close_question_open());
    });
    draw(&view, cx);
    assert!(view.read_with(cx, |this, _| this.pane_map_open()));
    cx.simulate_keystrokes("escape");
    draw(&view, cx);
    assert!(!view.read_with(cx, |this, _| this.input_modal()));

    view.update(cx, |this, _| {
        this.run_action(Command::CloseTab)
            .unwrap_or_else(|error| panic!("{error}"));
    });
    draw(&view, cx);
    cx.simulate_keystrokes("cmd-shift-m");
    draw(&view, cx);
    view.read_with(cx, |this, _| {
        assert_eq!(this.key_owner(), KeyOwner::CloseQuestion);
        assert!(!this.pane_map_open());
    });
    cx.simulate_keystrokes("escape");
    draw(&view, cx);
    assert_eq!(view.read_with(cx, |this, _| this.core_tabs().len()), tabs);
    cx.update(|window, cx| {
        let this = view.read(cx);
        assert!(!this.input_modal());
        assert!(this.terminal_focus.is_focused(window), "no keys");
    });
}
