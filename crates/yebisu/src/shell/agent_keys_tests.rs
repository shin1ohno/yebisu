//! Option held numbers the agents (#890) and Option-Command-number goes to
//! one (#891), whatever has the focus.
use super::{HELD, agent_number};
use crate::{
    app::Smoke,
    palette::tests::support::{Wire, connected},
    shell::close_ask::tests::{bounds, draw, list},
};
use gpui::{Entity, Keystroke, Modifiers, TestAppContext, VisualTestContext};
use sheprd_commands::Command;
use std::time::Duration;

#[test]
fn issue_891_only_option_command_and_a_digit_name_an_agent() {
    let number = |name: &'static str| {
        agent_number(&Keystroke::parse(name).unwrap_or_else(|e| panic!("{name}: {e}")))
    };
    assert_eq!(number("alt-cmd-1"), Some(1));
    assert_eq!(number("alt-cmd-9"), Some(9));
    for name in [
        "alt-cmd-0",
        "cmd-1",
        "alt-1",
        "alt-cmd-shift-1",
        "alt-cmd-a",
    ] {
        assert_eq!(number(name), None, "{name}");
    }
}

/// Which numbers are on screen.
fn numbers(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<usize> {
    draw(view, cx);
    (1..=12)
        .filter(|number| bounds(cx, &format!("agent-number-{number}")).is_some())
        .collect()
}

fn hold(cx: &mut VisualTestContext, modifiers: Modifiers) {
    cx.simulate_modifiers_change(modifiers);
    cx.executor()
        .advance_clock(HELD + Duration::from_millis(10));
    cx.run_until_parked();
}

fn input(wire: &Wire) -> usize {
    let Wire::Core(wire) = wire else {
        panic!("Herdr 2")
    };
    wire.try_iter().filter(|(channel, _)| *channel != 0).count()
}

/// Ten agents on Herdr 2, and what was typed before.
fn ten_agents(
    cx: &mut TestAppContext,
) -> (Entity<Smoke>, &mut VisualTestContext, Wire, Vec<String>) {
    let (view, cx, wire) = connected(cx, true);
    let agents: Vec<String> = (1..=10).map(|n| format!("t{n}")).collect();
    let states: Vec<_> = agents.iter().map(|id| (id.as_str(), "agent")).collect();
    list(&view, cx, &states);
    draw(&view, cx);
    input(&wire);
    (view, cx, wire, agents)
}

#[gpui::test]
fn issue_890_option_held_numbers_the_first_nine_agents(cx: &mut TestAppContext) {
    let (view, cx, wire, _) = ten_agents(cx);
    let nine: Vec<usize> = (1..=9).collect();
    assert_eq!(numbers(&view, cx), [0_usize; 0]);
    hold(cx, Modifiers::alt());
    assert_eq!(numbers(&view, cx), nine);
    cx.simulate_modifiers_change(Modifiers::none());
    assert_eq!(numbers(&view, cx), [0_usize; 0]);

    // With the palette's field focused, and with nothing focused.
    cx.simulate_keystrokes("cmd-shift-p");
    hold(cx, Modifiers::alt());
    assert_eq!(numbers(&view, cx), nine, "the palette has the focus");
    cx.simulate_modifiers_change(Modifiers::none());
    assert_eq!(numbers(&view, cx), [0_usize; 0]);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(input(&wire), 0, "a modifier typed something");
}

/// Option is also how characters are typed: that shows no numbers.
#[gpui::test]
fn issue_890_typing_with_option_shows_no_numbers(cx: &mut TestAppContext) {
    let (view, cx, _wire, _) = ten_agents(cx);
    cx.simulate_modifiers_change(Modifiers::alt());
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.simulate_keystrokes("alt-e");
    cx.executor().advance_clock(HELD * 2);
    assert_eq!(numbers(&view, cx), [0_usize; 0], "a key was pressed");
    // A second modifier is another chord.
    hold(cx, Modifiers::alt() | Modifiers::shift());
    assert_eq!(numbers(&view, cx), [0_usize; 0]);
    // Another app in front reports no release.
    hold(cx, Modifiers::alt());
    assert_eq!(numbers(&view, cx).len(), 9);
    cx.deactivate_window();
    assert_eq!(numbers(&view, cx), [0_usize; 0]);
}

/// Under a sheet, and while text is composed, the chord is not the agents'.
#[gpui::test]
fn issue_891_the_chord_waits_for_a_composition_and_a_sheet(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    list(&view, cx, &[("t1", "agent")]);
    draw(&view, cx);
    let answered = |cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.actions.key_status = None);
        cx.simulate_keystrokes("alt-cmd-2");
        view.read_with(cx, |this, _| this.actions.key_status.is_some())
    };
    assert!(answered(cx), "No agent 2");
    view.update(cx, |this, _| this.terminal.input.mark("あ", None));
    assert!(!answered(cx), "composing");
    let kept = view.read_with(cx, |this, _| this.terminal.input.composition.text.clone());
    assert_eq!(kept, "あ");
    view.update(cx, |this, _| this.terminal.input.mark("", None));
    assert!(answered(cx));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.actions.key_status = None;
            this.begin_settings_modal(window, cx);
        });
    });
    assert!(!answered(cx), "Settings is open");
}

#[gpui::test]
fn issue_891_the_chord_goes_to_the_agent_and_types_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    view.update(cx, |this, _| {
        this.run_action(Command::Tab)
            .unwrap_or_else(|e| panic!("new tab: {e}"));
    });
    let until = std::time::Instant::now() + Duration::from_secs(5);
    let shown = |this: &Smoke| {
        let tab = this.core_tabs().into_iter().find(|tab| tab.active)?;
        tab.panes.first().cloned()
    };
    while view.read_with(cx, |this, _| shown(this)).as_deref() == Some("t1") {
        assert!(std::time::Instant::now() < until, "no second tab");
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    list(&view, cx, &[("t1", "agent")]);
    draw(&view, cx);
    input(&wire);
    // ⌘ given to the program is the program's here too.
    view.update(cx, |this, _| {
        this.terminal.input.options.command_control = true;
        this.actions.terminal_priority = true;
    });
    cx.simulate_keystrokes("alt-cmd-1");
    draw(&view, cx);
    assert_ne!(
        view.read_with(cx, |this, _| shown(this)).as_deref(),
        Some("t1")
    );
    view.update(cx, |this, _| {
        this.terminal.input.options.command_control = false;
        this.actions.terminal_priority = false;
    });
    draw(&view, cx);
    std::thread::sleep(Duration::from_millis(100));
    input(&wire);
    cx.simulate_keystrokes("alt-cmd-2");
    let status = view.read_with(cx, |this, _| this.terminal_status());
    assert!(status.contains("No agent 2; 1 here"), "{status}");
    cx.simulate_keystrokes("alt-cmd-1");
    while view.read_with(cx, |this, _| shown(this)).as_deref() != Some("t1") {
        assert!(std::time::Instant::now() < until, "the chord did nothing");
        draw(&view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(input(&wire), 0, "the chord typed something");
}
