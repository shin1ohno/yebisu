//! A tap on a control that has a key shows that key while a hardware
//! keyboard is attached (#1833), on both Herdrs, through raw touches.
use super::SHOWN_FOR;
use crate::{
    app::Smoke,
    palette::tests::support::connected,
    shell::close_ask::tests::{bounds, draw, tap as tap_now},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

fn keyboard(view: &Entity<Smoke>, cx: &mut VisualTestContext, attached: bool) {
    view.update(cx, |this, _| {
        this.shell.fit.hardware_keyboard_attached = attached;
    });
    draw(view, cx);
}

/// A tap that is not the second of a double tap, which renames.
fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext, id: &str) {
    std::thread::sleep(Duration::from_millis(550));
    tap_now(view, cx, id);
}

/// What the palette shows for "Focus Tab `number`", as the hint puts it.
fn wanted(view: &Entity<Smoke>, cx: &mut VisualTestContext, number: u8) -> String {
    view.read_with(cx, |this, _| {
        let row = crate::actions::catalog(&this.terminal)
            .into_iter()
            .find(|row| row.info.command == Command::TabNumber(number))
            .unwrap_or_else(|| panic!("no row for tab {number}"));
        let keys =
            crate::actions::presentation::shortcut_labels(&this.terminal, &this.actions, &row);
        let key = keys
            .first()
            .unwrap_or_else(|| panic!("no key for tab {number}"));
        format!("{key} · Focus Tab {number}")
    })
}

/// The hint on screen: the state's text, painted with a width.
fn hint(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    let text = view.read_with(cx, |this, _| this.key_hint().map(str::to_owned));
    let painted = bounds(cx, "shell-key-hint").is_some_and(|b| b.size.width > gpui::px(40.));
    assert_eq!(painted, text.is_some(), "{text:?}");
    text
}

/// Until the answer to the last command arrived, so the next one may go.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_secs(5);
    while view.read_with(cx, |this, _| this.terminal.navigating.is_some()) {
        assert!(Instant::now() < until, "the command is still pending");
        draw(view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui::test]
fn issue_1833_a_tap_on_a_tab_shows_its_key(cx: &mut TestAppContext) {
    for core in [true, false] {
        let (view, cx, _wire) = connected(cx, core);
        draw(&view, cx);
        // Herdr 1's recorded space holds one tab; Herdr 2 gets a third.
        let index = if core { 2 } else { 0 };
        while view.read_with(cx, |this, _| this.row_tabs().len()) <= index {
            let tabs = view.read_with(cx, |this, _| this.row_tabs().len());
            view.update(cx, |this, _| {
                this.run_action(Command::Tab)
                    .unwrap_or_else(|e| panic!("new tab: {e}"));
            });
            let until = Instant::now() + Duration::from_secs(5);
            while view.read_with(cx, |this, _| this.row_tabs().len()) == tabs {
                assert!(Instant::now() < until, "no new tab");
                draw(&view, cx);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        view.update(cx, |this, _| this.shell.key_hint = Default::default());
        let tab = format!("shell-tab-{index}");
        let number = if core { 3 } else { 1 };
        let wanted = wanted(&view, cx, number);

        keyboard(&view, cx, false);
        tap(&view, cx, &tab);
        assert_eq!(hint(&view, cx), None, "core {core}: no keyboard");
        settle(&view, cx);

        keyboard(&view, cx, true);
        tap(&view, cx, &tab);
        assert_eq!(hint(&view, cx), Some(wanted.clone()), "core {core}");
        settle(&view, cx);
        cx.executor()
            .advance_clock(SHOWN_FOR + Duration::from_secs(1));
        draw(&view, cx);
        assert_eq!(hint(&view, cx), None, "core {core}: gone after a while");

        // The key itself needs no hint.
        let key = match (cfg!(target_os = "macos"), core) {
            (true, true) => "cmd-3",
            (true, false) => "cmd-1",
            (false, true) => "ctrl-shift-3",
            (false, false) => "ctrl-shift-1",
        };
        let pressed = gpui::Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        view.read_with(cx, move |this, _| {
            assert_eq!(
                crate::actions::shortcut(&this.terminal, &this.actions, &pressed),
                Some(Command::TabNumber(number)),
                "this machine's key for the tab"
            );
        });
        cx.simulate_keystrokes(key);
        draw(&view, cx);
        assert_eq!(hint(&view, cx), None, "core {core}: the key");
        settle(&view, cx);

        view.update(cx, |this, _| this.shell.key_hint.off = true);
        tap(&view, cx, &tab);
        assert_eq!(hint(&view, cx), None, "core {core}: turned off");
    }
}

/// The host's Herdr key is named in the prefix style, and none is named
/// while ⌘ belongs to the program.
#[gpui::test]
fn issue_1833_the_hint_names_the_key_that_works(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    keyboard(&view, cx, true);
    view.update(cx, |this, _| {
        this.actions.herdr_prefix = true;
        this.actions
            .host_keys
            .set_test_config(&this.terminal, "[keys]\nprefix = 'ctrl+a'\n");
    });
    tap(&view, cx, "shell-tab-0");
    assert_eq!(
        hint(&view, cx).as_deref(),
        Some("ctrl+a 1 · Focus Tab 1"),
        "the host's binding"
    );
    view.update(cx, |this, _| {
        this.actions.herdr_prefix = false;
        this.actions.terminal_priority = true;
        this.terminal.input.options.command_control = true;
    });
    tap(&view, cx, "shell-tab-0");
    assert_eq!(hint(&view, cx), None, "⌘1 goes to the program");
}

/// The same tap over and over stops explaining itself.
#[gpui::test]
fn issue_1833_a_command_is_hinted_three_times(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    keyboard(&view, cx, true);
    let shown: Vec<bool> = (0..4)
        .map(|_| {
            tap(&view, cx, "shell-tab-0");
            view.read_with(cx, |t, _| {
                eprintln!(
                    "DBG {:?} ren {:?} t {:?}",
                    t.terminal.live.status,
                    t.rename_open(),
                    t.shell.key_hint
                )
            });
            hint(&view, cx).is_some()
        })
        .collect();
    assert_eq!(shown, [true, true, true, false]);
}
