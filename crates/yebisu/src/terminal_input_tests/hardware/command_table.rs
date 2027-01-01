//! Who gets each chord with Command: the app or the program, for Command key:
//! Local and Ctrl, both priorities, both shortcut styles, Herdr 1 and 2.
//!
//! `Before` says what 2c5fd08 did. It was read in that commit
//! (`terminal_key_down_inner`, `shortcut_candidate`, `core_recognizes` and
//! `text_scale_key`), and this file, with `LATER_KEYS` off, passed there too.
use super::*;
use crate::{actions, app::Smoke};
use gpui::{Entity, Keystroke, VisualTestContext};
use sheprd_client::protocol::ClientMessage;
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
use window::{Herdr2Wire, herdr1, herdr2, keystroke, lift, press};

/// Whether this build has the chords that came after 2c5fd08.
const LATER_KEYS: bool = true;

/// What 2c5fd08 did with a chord, while Terminal priority with Command key:
/// Ctrl did not give it to the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// The app's, also with that priority.
    Always,
    /// The app's in both shortcut styles.
    App,
    /// The app's, but not in the Herdr prefix style.
    AppInIpadStyle,
    /// The same, on Herdr 1 only.
    AppOnHerdr1,
    /// Never the app's.
    Program,
}
use Before::{Always, App, AppInIpadStyle, AppOnHerdr1, Program};

/// The chords of the catalog whose commands came after 2c5fd08.
const LATER_COMMANDS: &[&str] = &["cmd-n", "cmd-[", "cmd-]", "cmd-shift-c", "cmd-shift-t"];

/// The chords of the command catalog. The test host's catalog has others for
/// the same commands, which `pressed` looks up.
const CATALOG: &[(&str, Before)] = &[
    ("cmd-t", AppInIpadStyle),
    ("cmd-d", AppInIpadStyle),
    ("cmd-shift-d", AppInIpadStyle),
    ("cmd-shift-]", AppInIpadStyle),
    ("cmd-shift-[", AppInIpadStyle),
    ("cmd-alt-left", AppInIpadStyle),
    ("cmd-alt-right", AppInIpadStyle),
    ("cmd-alt-up", AppInIpadStyle),
    ("cmd-alt-down", AppInIpadStyle),
    ("cmd-alt-]", AppInIpadStyle),
    ("cmd-alt-[", AppInIpadStyle),
    ("cmd-shift-enter", AppInIpadStyle),
    ("cmd-w", AppInIpadStyle),
    ("cmd-shift-w", AppInIpadStyle),
    ("cmd-b", AppInIpadStyle),
    ("cmd-1", AppInIpadStyle),
    ("cmd-2", AppInIpadStyle),
    ("cmd-3", AppInIpadStyle),
    ("cmd-4", AppInIpadStyle),
    ("cmd-5", AppInIpadStyle),
    ("cmd-6", AppInIpadStyle),
    ("cmd-7", AppInIpadStyle),
    ("cmd-8", AppInIpadStyle),
    ("cmd-9", AppInIpadStyle),
    ("cmd-shift-n", AppOnHerdr1),
    ("cmd-f", AppOnHerdr1),
    ("cmd-n", Program),
    ("cmd-[", Program),
    ("cmd-]", Program),
    ("cmd-shift-c", Program),
    ("cmd-shift-t", Program),
];

/// The chords the app reads itself, and some that it never took.
const OTHERS: &[(&str, Before)] = &[
    ("cmd-,", Always),
    ("cmd-shift-p", App),
    ("cmd-/", App),
    ("cmd-=", App),
    ("cmd-+", App),
    ("cmd--", App),
    ("cmd-0", App),
    ("cmd-c", App),
    ("cmd-v", App),
    ("cmd-alt-c", AppInIpadStyle),
    ("cmd-shift-v", AppInIpadStyle),
    ("cmd-e", Program),
    ("cmd-p", Program),
    ("cmd-shift-m", Program),
    ("cmd-alt-1", Program),
    ("cmd-alt-2", Program),
    ("cmd-alt-3", Program),
    ("cmd-alt-4", Program),
    ("cmd-alt-5", Program),
    ("cmd-alt-6", Program),
    ("cmd-alt-7", Program),
    ("cmd-alt-8", Program),
    ("cmd-alt-9", Program),
    ("cmd-a", Program),
    ("cmd-k", Program),
    ("cmd-r", Program),
    ("cmd-shift-e", Program),
];

#[derive(Clone, Copy, Debug)]
struct Case {
    herdr2: bool,
    ctrl: bool,
    terminal_priority: bool,
    prefix_style: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gets {
    App,
    Program,
    Nobody,
}

/// The key to press on the test host. UIKit names a shifted sign by itself,
/// without Shift (`normalize_shortcut`).
fn pressed(chord: &'static str, catalog: bool) -> Keystroke {
    let name = if catalog {
        sheprd_commands::platform_default(chord)
    } else {
        chord
    };
    let mut key = keystroke(name, None);
    let sign = match key.key.as_str() {
        "[" => "{",
        "]" => "}",
        _ => return key,
    };
    if key.modifiers.shift {
        (key.key, key.modifiers.shift) = (sign.into(), false);
    }
    key
}

fn expected(case: Case, chord: &str, catalog: bool, before: Before) -> Gets {
    let masked = case.ctrl && case.terminal_priority;
    let app = match before {
        Always => true,
        App => !masked,
        AppInIpadStyle => !masked && !case.prefix_style,
        AppOnHerdr1 => !masked && !case.prefix_style && !case.herdr2,
        Program => false,
    };
    // The chords that came later. With Command key: Ctrl they are what they
    // were, with either priority.
    let later = matches!(chord, "cmd-a" | "cmd-e" | "cmd-p" | "cmd-shift-m")
        || chord.starts_with("cmd-alt-") && chord.ends_with(|end: char| end.is_ascii_digit())
        || LATER_COMMANDS.contains(&chord) && !case.prefix_style
        || chord == "cmd-f" && case.herdr2 && !case.prefix_style;
    if app || LATER_KEYS && later && !case.ctrl {
        Gets::App
    } else if case.ctrl || catalog {
        // The test host's catalog chords hold Control already.
        Gets::Program
    } else {
        Gets::Nobody
    }
}

enum Wire {
    Herdr1(Receiver<ClientMessage>),
    Herdr2(Herdr2Wire),
}

impl Wire {
    /// Whether a key reached the program. A key that
    /// should arrive is waited for.
    fn key_arrived(
        &self,
        view: &Entity<Smoke>,
        cx: &mut VisualTestContext,
        expected: bool,
    ) -> bool {
        let wait = Duration::from_millis(if expected { 5000 } else { 30 });
        let until = Instant::now() + wait;
        while Instant::now() < until {
            view.update(cx, |this, _| {
                this.terminal.size = None;
                this.refresh_terminal_input();
                this.flush_terminal();
            });
            let step = Duration::from_millis(5);
            let arrived = match self {
                Self::Herdr1(wire) => matches!(
                    wire.recv_timeout(step),
                    Ok(ClientMessage::ClientShellPaneInput { .. })
                ),
                // Channel 0 holds what the app asks the host for.
                Self::Herdr2(wire) => matches!(wire.recv_timeout(step), Ok((1.., _))),
            };
            if arrived {
                return true;
            }
        }
        false
    }
}

fn check(cx: &mut TestAppContext, herdr2_host: bool, ctrl: bool, terminal_priority: bool) {
    let rows = CATALOG
        .iter()
        .map(|(chord, before)| (*chord, true, *before))
        .chain(
            OTHERS
                .iter()
                .map(|(chord, before)| (*chord, false, *before)),
        );
    let rows: Vec<_> = rows.collect();
    let mut wrong = Vec::new();
    for prefix_style in [false, true] {
        let case = Case {
            herdr2: herdr2_host,
            ctrl,
            terminal_priority,
            prefix_style,
        };
        // What the app did can cover the terminal, so the next chord gets a
        // window of its own then.
        let mut shown: Option<(Entity<Smoke>, Wire)> = None;
        let mut window = cx.clone();
        let mut visual: Option<VisualTestContext> = None;
        for &(chord, catalog, before) in &rows {
            if shown.is_none() {
                let (view, wire, mut context) = if herdr2_host {
                    let (view, context, wire) = herdr2(&mut window, false);
                    (view, Wire::Herdr2(wire), context.clone())
                } else {
                    let (view, context, wire) = herdr1(&mut window, false);
                    (view, Wire::Herdr1(wire), context.clone())
                };
                view.update(&mut context, |this, _| {
                    this.terminal.input.options.command_control = ctrl;
                    this.actions.terminal_priority = terminal_priority;
                    this.actions.herdr_prefix = prefix_style;
                });
                shown = Some((view, wire));
                visual = Some(context);
            }
            let (Some((view, wire)), Some(cx)) = (&shown, &mut visual) else {
                panic!("no window");
            };
            let wanted = expected(case, chord, catalog, before);
            let key = pressed(chord, catalog);
            let taken = press(view, cx, key.clone(), false);
            let arrived = wire.key_arrived(view, cx, wanted == Gets::Program);
            let got = match (taken, arrived) {
                (_, true) => Gets::Program,
                (true, false) => Gets::App,
                (false, false) => Gets::Nobody,
            };
            if got != wanted {
                wrong.push((case, chord, wanted, got));
            }
            if got == Gets::App || got != wanted {
                view.update(cx, |this, _| {
                    this.terminal.link.pause();
                    this.terminal.core.take();
                });
                shown = None;
            } else {
                lift(cx, key);
                while wire.key_arrived(view, cx, false) {}
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
fn herdr1_command_local(cx: &mut TestAppContext) {
    check(cx, false, false, false);
}

#[gpui::test]
fn herdr1_command_local_with_terminal_priority(cx: &mut TestAppContext) {
    check(cx, false, false, true);
}

#[gpui::test]
fn herdr1_command_as_control(cx: &mut TestAppContext) {
    check(cx, false, true, false);
}

#[gpui::test]
fn herdr1_command_as_control_with_terminal_priority(cx: &mut TestAppContext) {
    check(cx, false, true, true);
}

#[gpui::test]
fn herdr2_command_local(cx: &mut TestAppContext) {
    check(cx, true, false, false);
}

#[gpui::test]
fn herdr2_command_local_with_terminal_priority(cx: &mut TestAppContext) {
    check(cx, true, false, true);
}

#[gpui::test]
fn herdr2_command_as_control(cx: &mut TestAppContext) {
    check(cx, true, true, false);
}

#[gpui::test]
fn herdr2_command_as_control_with_terminal_priority(cx: &mut TestAppContext) {
    check(cx, true, true, true);
}

/// A command that gets a chord later cannot be left out of the table.
#[test]
fn the_table_has_every_chord_of_the_catalog() {
    let in_table = |chord: &str| {
        let mut rows = CATALOG.iter().chain(OTHERS);
        rows.any(|(row, _)| *row == chord)
    };
    let mut missing: Vec<&str> = Vec::new();
    for info in sheprd_commands::COMMANDS {
        let chords = info.base_shortcuts().iter();
        missing.extend(
            chords
                .copied()
                .filter(|chord| actions::supported(info.command) && !in_table(chord)),
        );
    }
    assert!(missing.is_empty(), "{missing:?}");
}
