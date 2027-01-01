//! The palette's rows over a Herdr 2 host (docs/command-palette.md, step 5),
//! read from what is painted.
use super::rig::{PATIENCE, Peer, Received, Rig};
use crate::{actions, app::Smoke, core::TabInfo};
use gpui::{Keystroke, Modifiers, TestAppContext, px, size};
use sheprd_commands::Command;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const TREE_FLOAT: &str = include_str!("../../../fixtures/herdr-app/tree-float.json");
const TWO_SPACES: &str = include_str!("../../../fixtures/herdr-app/two-spaces.json");
const UNREADABLE: &str = include_str!("../../../fixtures/herdr-app/unreadable-root.json");

/// Every row of the palette.
const ROWS: [&str; 37] = [
    // keep-sorted start
    "close_pane",
    "close_tab",
    "decrease_font_size",
    "find",
    "focus_down",
    "focus_left",
    "focus_right",
    "focus_tab_1",
    "focus_tab_2",
    "focus_tab_3",
    "focus_tab_4",
    "focus_tab_5",
    "focus_tab_6",
    "focus_tab_7",
    "focus_tab_8",
    "focus_tab_9",
    "focus_up",
    "increase_font_size",
    "new_tab",
    "new_workspace",
    "next_pane",
    "next_tab",
    "previous_pane",
    "previous_tab",
    "rename_pane",
    "rename_tab",
    "rename_workspace",
    "reset_font_size",
    "resize_mode",
    "resize_pane_down",
    "resize_pane_left",
    "resize_pane_right",
    "resize_pane_up",
    "split_down",
    "split_right",
    "toggle_sidebar",
    "toggle_zoom",
    // keep-sorted end
];

/// The rows that need a second pane.
const PAIR: [&str; 12] = [
    // keep-sorted start
    "focus_down",
    "focus_left",
    "focus_right",
    "focus_up",
    "next_pane",
    "previous_pane",
    "resize_mode",
    "resize_pane_down",
    "resize_pane_left",
    "resize_pane_right",
    "resize_pane_up",
    "toggle_zoom",
    // keep-sorted end
];
const RESIZE: [&str; 5] = [
    // keep-sorted start
    "resize_mode",
    "resize_pane_down",
    "resize_pane_left",
    "resize_pane_right",
    "resize_pane_up",
    // keep-sorted end
];

/// The rows drawn as unavailable, each with its reason; every other row is
/// drawn as available.
#[derive(Clone, Debug, Default, PartialEq)]
struct Off(BTreeMap<String, String>);

impl Off {
    fn with(mut self, reason: &str, rows: &[&str]) -> Self {
        for row in rows {
            self.0.insert((*row).to_owned(), reason.to_owned());
        }
        self
    }

    /// `Tab N` for each number past the tabs that exist.
    fn missing_tabs(mut self, count: usize) -> Self {
        for number in count + 1..=9 {
            self.0.insert(
                format!("focus_tab_{number}"),
                format!("Tab {number} is missing; {count} tabs here"),
            );
        }
        self
    }

    /// Every row that could run has `reason` instead.
    fn all_others(mut self, reason: &str) -> Self {
        for row in ROWS {
            self.0
                .entry(row.to_owned())
                .or_insert_with(|| reason.to_owned());
        }
        self
    }

    fn on(mut self, rows: &[&str]) -> Self {
        for row in rows {
            self.0.remove(*row);
        }
        self
    }

    fn rows(&self) -> Vec<&str> {
        self.0.keys().map(String::as_str).collect()
    }
}

/// Herdr 2 has no search and no spaces to create, and never renames a pane.
fn lacks() -> Off {
    Off::default()
        .with(
            "Command unavailable on this host",
            &["find", "new_workspace"],
        )
        .with("Not available on Herdr 2 yet", &["rename_pane"])
}

/// A host without a `herdr-app` document, with `tabs` tabs.
fn plain(tabs: usize) -> Off {
    let off = lacks()
        .with(
            "Only herdr-app spaces and tabs can be renamed",
            &["rename_tab", "rename_workspace"],
        )
        .missing_tabs(tabs);
    if tabs < 2 {
        off.with(
            "At least two tabs are required",
            &["next_tab", "previous_tab"],
        )
    } else {
        off
    }
}

const ONE_PANE: &str = "At least two panes are required";
const EDGE: &str = "No pane in that direction";
/// The rows no line or neighbour above or below leaves unavailable.
const UP_DOWN: [&str; 4] = [
    "focus_down",
    "focus_up",
    "resize_pane_down",
    "resize_pane_up",
];
const LEFT_RIGHT: [&str; 4] = [
    "focus_left",
    "focus_right",
    "resize_pane_left",
    "resize_pane_right",
];

/// What the open palette draws. The numbered tabs that do not exist share
/// one row until a search asks for them.
#[track_caller]
fn drawn(rig: &mut Rig, state: &str) -> Off {
    let rows = rig.view.read_with(rig.cx, |this, _| {
        this.palette_catalog()
            .into_iter()
            .filter(|row| row.info.command != Command::Palette)
            .map(|row| (row.info.name, row.label, row.reason))
            .collect::<Vec<_>>()
    });
    let mut names = rows.iter().map(|(name, ..)| *name).collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ROWS, "{state}: the palette's rows changed");
    let mut off = Off::default();
    let mut unread = rows;
    for search in ["", "Tab"] {
        rig.cx.simulate_input(search);
        rig.cx.run_until_parked();
        unread.retain(|(name, label, reason)| {
            let on = rig.painted(&format!("palette-label-{label}")).is_some();
            let grey = rig.painted(&format!("palette-label-⊘ {label}")).is_some();
            let row = rig.painted(&format!("palette-row-{name}")).is_some();
            let why = rig.painted(&format!("palette-reason-{name}")).is_some();
            assert_eq!(row, on || grey, "{state}: {name}");
            assert!(!(on && grey), "{state}: {name} is drawn both ways");
            assert_eq!(grey, why, "{state}: {name}: reason drawn");
            if grey {
                let text = reason.clone().unwrap_or_default();
                assert!(
                    rig.painted(&format!("palette-reason-{name}-{text}"))
                        .is_some(),
                    "{state}: {name} does not draw its reason {text:?}"
                );
                off.0.insert((*name).to_owned(), text);
            }
            !row
        });
        assert!(
            unread
                .iter()
                .all(|(name, ..)| name.starts_with("focus_tab_")),
            "{state}: not drawn: {unread:?}"
        );
        if unread.is_empty() {
            return off;
        }
    }
    panic!("{state}: no search draws {unread:?}");
}

fn tab(this: &Smoke) -> Option<TabInfo> {
    this.core_tabs().into_iter().find(|tab| tab.active)
}

/// Runs `command` as the app does and waits until the host's tabs show it.
#[track_caller]
fn run(rig: &mut Rig, command: Command, shown: impl Fn(&Smoke) -> bool) {
    rig.ready();
    rig.view.update(rig.cx, |this, _| {
        this.run_action(command)
            .unwrap_or_else(|e| panic!("{command:?}: {e}"))
    });
    rig.pump(&format!("{command:?}"), |this| shown(this));
    rig.ready();
}

fn panes(count: usize, focused: usize) -> impl Fn(&Smoke) -> bool {
    move |this| tab(this).is_some_and(|t| t.panes.len() == count && t.focused_pane == focused)
}

fn tabs(count: usize, current: usize) -> impl Fn(&Smoke) -> bool {
    move |this| {
        let tabs = this.core_tabs();
        tabs.len() == count && tabs.iter().position(|tab| tab.active) == Some(current)
    }
}

/// Visits every state of step 5 and hands over what the palette draws in it,
/// beside what it should draw.
fn visit(cx: &mut TestAppContext, check: &mut dyn FnMut(&str, &Off, &Off)) {
    let mut look = |rig: &mut Rig, state: &str, want: Off| {
        if state.starts_with("Terminal priority") {
            rig.press_keys("ctrl-b ?");
            rig.assert_palette(true, "the prefix's help");
        } else {
            rig.open_palette(state);
        }
        let got = drawn(rig, state);
        rig.close_palette();
        check(state, &got, &want);
    };
    let one_pane = |tabs: usize| plain(tabs).with(ONE_PANE, &PAIR);
    let beside = |tabs: usize| plain(tabs).with(EDGE, &UP_DOWN);
    let stacked = |tabs: usize| plain(tabs).with(EDGE, &LEFT_RIGHT);

    let mut rig = Rig::herdr2(cx, None, 2400.);
    let rig = &mut rig;
    look(rig, "one tab, one pane", one_pane(1));
    run(rig, Command::Tab, tabs(2, 1));
    look(rig, "two tabs, the last current", one_pane(2));
    run(rig, Command::PreviousTab, tabs(2, 0));
    look(rig, "two tabs, the first current", one_pane(2));
    run(rig, Command::Tab, tabs(3, 2));
    look(rig, "three tabs, the last current", one_pane(3));
    run(rig, Command::PreviousTab, tabs(3, 1));
    look(rig, "three tabs, the middle one current", one_pane(3));
    run(rig, Command::PreviousTab, tabs(3, 0));
    look(rig, "three tabs, the first current", one_pane(3));

    run(rig, Command::SplitRight, panes(2, 1));
    look(
        rig,
        "side by side, the right pane focused",
        beside(3).with(EDGE, &["focus_right"]),
    );
    run(rig, Command::FocusLeft, panes(2, 0));
    look(
        rig,
        "side by side, the left pane focused",
        beside(3).with(EDGE, &["focus_left"]),
    );
    run(rig, Command::Zoom, |this| {
        tab(this).is_some_and(|t| t.zoomed)
    });
    look(
        rig,
        "side by side, the left pane zoomed",
        beside(3)
            .with(EDGE, &["focus_left"])
            .with("Unzoom the pane first", &RESIZE),
    );
    run(rig, Command::Zoom, |this| {
        tab(this).is_some_and(|t| !t.zoomed)
    });
    run(rig, Command::SplitRight, panes(3, 1));
    run(rig, Command::FocusLeft, panes(3, 0));
    look(
        rig,
        "three side by side, the left pane focused",
        beside(3).with(EDGE, &["focus_left"]),
    );
    // Between two openings the focus moves by the palette's own row...
    rig.open_palette("pal/5.7");
    rig.find_row("focus_right");
    rig.press_keys("enter");
    rig.assert_palette(false, "Focus Right ran");
    rig.pump("Focus Right", |this| panes(3, 1)(this));
    rig.ready();
    look(
        rig,
        "three side by side, the middle pane focused by Focus Right",
        beside(3),
    );
    // ...and by a tap on another pane's row in the … menu.
    rig.click_on("shell-more");
    rig.click_on("shell-overflow-item-Pane 3");
    rig.pump("the tapped pane is focused", |this| panes(3, 2)(this));
    rig.ready();
    look(
        rig,
        "three side by side, the right pane focused by a tap",
        beside(3).with(EDGE, &["focus_right"]),
    );

    run(rig, Command::NextTab, tabs(3, 1));
    run(rig, Command::SplitDown, panes(2, 1));
    look(
        rig,
        "stacked, the lower pane focused",
        stacked(3).with(EDGE, &["focus_down"]),
    );
    run(rig, Command::FocusUp, panes(2, 0));
    look(
        rig,
        "stacked, the upper pane focused",
        stacked(3).with(EDGE, &["focus_up"]),
    );
    let upper = || stacked(3).with(EDGE, &["focus_up"]);

    rig.cx.simulate_resize(size(px(480.), px(1200.)));
    rig.ready();
    look(
        rig,
        "a window too narrow for the sidebar",
        upper().with("Window too narrow", &["toggle_sidebar"]),
    );
    rig.cx.simulate_resize(size(px(2400.), px(1200.)));
    rig.ready();

    give_keys_to_the_terminal(rig, true);
    look(
        rig,
        "Terminal priority with Command key: Ctrl",
        upper().all_others("Shortcut priority is Terminal"),
    );
    give_keys_to_the_terminal(rig, false);

    // Search, spaces and pane names are refused for reasons of their own.
    let away = |reason: &str| {
        lacks()
            .all_others(reason)
            .with("Not connected", &["rename_tab", "rename_workspace"])
            .on(&[
                "decrease_font_size",
                "increase_font_size",
                "reset_font_size",
                "toggle_sidebar",
            ])
    };
    rig.lose_host();
    look(
        rig,
        "the host lost, before the redial",
        away("Host disconnected"),
    );
    let dial = rig.redial();
    look(
        rig,
        "the host lost, dialing",
        away("Waiting for Herdr 2 session"),
    );
    rig.fail(dial);
    look(
        rig,
        "the host lost, after a failed redial",
        away("Host disconnected"),
    );

    for (state, document, live, want) in [
        (
            "a readable herdr-app layout",
            TWO_SPACES,
            &["t1", "t2", "t30"][..],
            one_pane(2).on(&["rename_tab", "rename_workspace"]),
        ),
        (
            "an unreadable herdr-app layout",
            UNREADABLE,
            &["t1"][..],
            one_pane(1).with(
                "Can't read the herdr-app layout; Rename needs it",
                &["rename_tab", "rename_workspace"],
            ),
        ),
        (
            "a layout the iPad cannot change",
            TREE_FLOAT,
            &["t1", "t2"][..],
            beside(1)
                .on(&["rename_tab", "rename_workspace"])
                .with(EDGE, &["focus_left"])
                .with(
                    "This tab's herdr-app layout can't be changed on the iPad",
                    &["close_pane", "split_down", "split_right"],
                )
                .with(
                    "This tab's herdr-app layout can't be changed on the iPad",
                    &RESIZE,
                ),
        ),
    ] {
        let mut rig = Rig::herdr2(cx, Some((document, live)), 2400.);
        look(&mut rig, state, want);
    }
}

/// Herdr prefix style with Shortcut priority: Terminal and Command key: Ctrl,
/// the state in which no ⌘ key and no menu row runs a command.
fn give_keys_to_the_terminal(rig: &mut Rig, on: bool) {
    rig.view.update(rig.cx, |this, cx| {
        this.actions.herdr_prefix = on;
        this.actions.terminal_priority = on;
        this.terminal.input.options.command_control = on;
        // Already read, so no answer arrives between the prefix and its key.
        this.actions.host_keys.set_test_config(&this.terminal, "");
        cx.notify();
    });
    rig.cx.run_until_parked();
}

/// pal/5.1 to 5.7, 5.9 and 5.10.
#[gpui::test]
fn the_right_rows_are_drawn_as_available_in_every_state(cx: &mut TestAppContext) {
    let mut states = 0;
    visit(cx, &mut |state, got, want| {
        states += 1;
        let items = match state {
            _ if state.starts_with("one tab") => "pal/5.1 pal/5.2 pal/5.9 pal/5.10",
            _ if state.contains("tabs, the") => "pal/5.3 pal/5.9 pal/5.10",
            _ if state.starts_with("three side by side") => "pal/5.4 pal/5.5 pal/5.7",
            _ if state.starts_with("side by side") => "pal/5.4 pal/5.5",
            _ if state.starts_with("stacked") => "pal/5.4 pal/5.6",
            _ if state.contains("herdr-app layout") => "pal/5.10",
            _ => "pal/5.9 pal/5.10",
        };
        assert_eq!(
            got.rows(),
            want.rows(),
            "{items}: {state}: unavailable rows"
        );
    });
    assert_eq!(states, 22, "every state was visited");
}

/// pal/5.11.
#[gpui::test]
fn every_disabled_row_states_its_true_reason(cx: &mut TestAppContext) {
    visit(cx, &mut |state, got, want| {
        let wrong = want
            .0
            .iter()
            .filter(|(row, reason)| got.0.get(*row).is_some_and(|text| text != *reason))
            .map(|(row, reason)| (row, reason, got.0.get(row)))
            .collect::<Vec<_>>();
        assert!(
            wrong.is_empty(),
            "pal/5.11: {state}: (row, its cause, what it says): {wrong:?}"
        );
        assert_eq!(got.rows(), want.rows(), "pal/5.11: {state}");
    });
}

/// Everything a command of the palette can change.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    tabs: Vec<Shown>,
    current: usize,
    resizing: bool,
    asking: bool,
    rail: bool,
    percent: u16,
    palette: bool,
    find: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    id: String,
    panes: Vec<String>,
    focused: usize,
    zoomed: bool,
}

const NEW: &str = "new";

impl Seen {
    fn of(this: &Smoke) -> Self {
        let tabs = this.core_tabs();
        Self {
            current: tabs.iter().position(|tab| tab.active).unwrap_or(usize::MAX),
            tabs: tabs
                .into_iter()
                .map(|tab| Shown {
                    id: tab.id,
                    panes: tab.panes,
                    focused: tab.focused_pane,
                    zoomed: tab.zoomed,
                })
                .collect(),
            resizing: this.shell.panes.resize.is_some(),
            asking: this.shell.panes.close.is_some(),
            rail: this.actions.board_hidden,
            percent: this.text_scale.chosen.percent(),
            palette: this.actions.palette.is_open(),
            find: this.find.is_some(),
        }
    }

    /// The tabs and panes `before` did not have, by one name.
    fn since(mut self, before: &Self) -> Self {
        let known = |id: &String| {
            before
                .tabs
                .iter()
                .any(|tab| tab.id == *id || tab.panes.contains(id))
        };
        for tab in &mut self.tabs {
            for id in std::iter::once(&mut tab.id).chain(&mut tab.panes) {
                if !known(id) {
                    *id = NEW.into();
                }
            }
        }
        self
    }

    /// The effect of the command `name`, written out here.
    fn after(mut self, name: &str) -> Self {
        let count = self.tabs.len();
        let tab = &mut self.tabs[self.current];
        let panes = tab.panes.len();
        match name {
            "focus_left" | "previous_pane" | "focus_up" => {
                tab.focused = (tab.focused + panes - 1) % panes;
            }
            "focus_right" | "next_pane" | "focus_down" => tab.focused = (tab.focused + 1) % panes,
            "toggle_zoom" => tab.zoomed ^= true,
            "split_right" | "split_down" => {
                tab.focused += 1;
                tab.panes.insert(tab.focused, NEW.into());
            }
            "close_pane" => self.asking = true,
            "toggle_sidebar" => self.rail ^= true,
            "increase_font_size" => {
                self.percent = match self.percent {
                    100 => 110,
                    110 => 125,
                    other => other,
                }
            }
            "decrease_font_size" => {
                self.percent = match self.percent {
                    125 => 110,
                    other => other,
                }
            }
            "reset_font_size" => self.percent = 100,
            "next_tab" => self.current = (self.current + 1) % count,
            "previous_tab" => self.current = (self.current + count - 1) % count,
            "focus_tab_1" => self.current = 0,
            "focus_tab_2" => self.current = 1,
            "focus_tab_3" => self.current = 2,
            "new_tab" => {
                self.current = count;
                self.tabs.push(Shown {
                    id: NEW.into(),
                    panes: vec![NEW.into()],
                    focused: 0,
                    zoomed: false,
                });
            }
            "close_tab" => {
                self.tabs.remove(self.current);
                self.current = self.current.min(count - 2);
            }
            other => panic!("no effect written for {other}"),
        }
        self
    }
}

/// The keys a drawn keycap names, for each of its alternatives: the iPad
/// style's glyphs or the host config's words. A shifted symbol arrives from
/// UIKit as the symbol, without Shift.
fn keys_of(cap: &str) -> Vec<Vec<Keystroke>> {
    cap.split(" / ")
        .map(|chords| chords.split(' ').map(key_of).collect())
        .collect()
}

fn key_of(chord: &str) -> Keystroke {
    let mut modifiers = Modifiers::none();
    let mut rest = chord;
    while let Some(glyph) = rest.chars().next().filter(|_| rest.chars().count() > 1) {
        match glyph {
            '⌘' => modifiers.platform = true,
            '⌃' => modifiers.control = true,
            '⌥' => modifiers.alt = true,
            '⇧' => modifiers.shift = true,
            _ => break,
        }
        rest = &rest[glyph.len_utf8()..];
    }
    for (word, modifier) in [
        ("ctrl+", &mut modifiers.control),
        ("shift+", &mut modifiers.shift),
        ("alt+", &mut modifiers.alt),
    ] {
        if let Some(key) = rest.strip_prefix(word) {
            *modifier = true;
            rest = key;
        }
    }
    let mut key = Keystroke {
        key: match rest.to_lowercase().as_str() {
            "minus" => "-".into(),
            name => name.into(),
        },
        modifiers,
        ..Keystroke::default()
    };
    actions::normalize_shortcut(&mut key);
    key
}

/// pal/5.12, with the iPad's own ⌘ chords on every system.
#[gpui::test]
fn every_keycap_runs_its_command(cx: &mut TestAppContext) {
    // Each command where it can run, from three tabs, the last one current
    // and split side by side.
    const ORDER: [&str; 24] = [
        "focus_left",
        "focus_right",
        "next_pane",
        "previous_pane",
        "toggle_zoom",
        "toggle_zoom",
        "toggle_sidebar",
        "toggle_sidebar",
        "increase_font_size",
        "decrease_font_size",
        "reset_font_size",
        "close_pane",
        "next_tab",
        "previous_tab",
        "focus_tab_1",
        "focus_tab_2",
        "focus_tab_3",
        "split_down",
        "focus_up",
        "focus_down",
        "split_right",
        "new_tab",
        "close_tab",
        "focus_tab_1",
    ];
    for prefix in [false, true] {
        let mut rig = Rig::herdr2(cx, None, 2400.);
        let rig = &mut rig;
        run(rig, Command::Tab, tabs(2, 1));
        run(rig, Command::Tab, tabs(3, 2));
        run(rig, Command::SplitRight, panes(2, 1));
        rig.view.update(rig.cx, |this, _| {
            this.terminal.ipad_keys = true;
            this.actions.herdr_prefix = prefix;
            this.actions.host_keys.set_test_config(
                &this.terminal,
                "[keys]\nprefix = 'ctrl+a'\nnew_tab = ['prefix+t', 'alt+t']\n\
                 focus_pane_left = 'alt+left'\nzoom = 'prefix+shift+z'\n",
            );
        });
        // What the palette names, for the rows that can run and the others.
        let (runnable, refused) = keycaps(rig);
        let new_tab = if prefix { "ctrl+a t / alt+t" } else { "⌘T" };
        assert_eq!(runnable["new_tab"], new_tab, "pal/5.12: the keys in use");
        for name in runnable.keys().filter(|name| !ORDER.contains(name)) {
            assert_eq!(
                runnable[name], "—",
                "pal/5.12: {name} names a key that this test does not press"
            );
        }

        let mut seen = rig.view.read_with(rig.cx, |this, _| Seen::of(this));
        for (name, cap) in refused.iter().filter(|(_, cap)| *cap != "—") {
            for keys in keys_of(cap) {
                keys.into_iter().for_each(|key| rig.press(key));
            }
            rig.received_until_now();
            assert_eq!(
                rig.view.read_with(rig.cx, |this, _| Seen::of(this)),
                seen,
                "pal/5.12: the struck-out {cap} of {name} ran something"
            );
        }
        for name in ORDER {
            let (runnable, _) = keycaps(rig);
            let cap = runnable
                .get(name)
                .unwrap_or_else(|| panic!("pal/5.12: {name} cannot run here"));
            for keys in keys_of(cap) {
                assert_eq!(
                    rig.view.read_with(rig.cx, |this, _| Seen::of(this)),
                    seen,
                    "pal/5.12: something ran before {cap} ({name})"
                );
                let want = seen.clone().after(name);
                keys.into_iter().for_each(|key| rig.press(key));
                let before = seen.clone();
                seen = settle(rig, &before, &want);
                assert_eq!(
                    seen.clone().since(&before),
                    want,
                    "pal/5.12: {cap} is drawn beside {name}, prefix style {prefix}"
                );
                // Text sizes pressed in one instant count as a held key.
                rig.cx.executor().advance_clock(Duration::from_secs(1));
                if seen.asking {
                    rig.view
                        .update(rig.cx, |this, _| this.shell.panes.close = None);
                    seen.asking = false;
                }
                rig.ready();
            }
        }
    }
}

/// The drawn keycap of every row that can run, and of every other row.
#[track_caller]
fn keycaps(
    rig: &mut Rig,
) -> (
    BTreeMap<&'static str, String>,
    BTreeMap<&'static str, String>,
) {
    rig.open_palette("pal/5.12");
    let rows = rig.view.read_with(rig.cx, |this, _| {
        this.palette_catalog()
            .into_iter()
            .filter(|row| row.info.command != Command::Palette)
            .map(|row| {
                let keys =
                    actions::presentation::shortcut_labels(&this.terminal, &this.actions, &row);
                let cap = if keys.is_empty() {
                    "—".into()
                } else {
                    keys.join(" / ")
                };
                (row.info.name, row.available, cap)
            })
            .collect::<Vec<_>>()
    });
    let (mut runnable, mut refused) = (BTreeMap::new(), BTreeMap::new());
    for (name, available, cap) in rows {
        // Past the folded tabs every row is drawn with this very text.
        if rig.painted(&format!("palette-row-{name}")).is_some() {
            assert!(
                rig.painted(&format!("palette-keycap-{name}-{cap}"))
                    .is_some(),
                "pal/5.12: {name} does not draw {cap}"
            );
        } else {
            assert!(
                !available && name.starts_with("focus_tab_"),
                "{name} is not drawn"
            );
        }
        if available {
            runnable.insert(name, cap);
        } else {
            refused.insert(name, cap);
        }
    }
    rig.close_palette();
    rig.ready();
    (runnable, refused)
}

/// Waits until the view shows `want`, or gives back what it shows instead.
fn settle(rig: &mut Rig, before: &Seen, want: &Seen) -> Seen {
    let deadline = Instant::now() + PATIENCE;
    loop {
        rig.cx.run_until_parked();
        let seen = rig.view.update(rig.cx, |this, cx| {
            this.poll_terminal(cx);
            Seen::of(this)
        });
        if seen.clone().since(before) == *want || Instant::now() > deadline {
            return seen;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Return,
    Tap,
}

/// pal/5.13 (Return) and pal/5.14 (tap).
#[gpui::test]
fn return_or_a_tap_on_a_disabled_row_sends_nothing(cx: &mut TestAppContext) {
    let mut rig = Rig::herdr2(cx, None, 1200.);
    let rig = &mut rig;
    let before = rig.view.read_with(rig.cx, |this, _| Seen::of(this));
    // With the keys given to the terminal, only the palette itself stands
    // between New Tab and a new tab: the host could make one.
    for (masked, names) in [
        (true, &["new_tab", "close_tab", "split_right"][..]),
        (
            false,
            &[
                "next_tab",
                "focus_right",
                "focus_tab_9",
                "find",
                "new_workspace",
                "rename_pane",
                MISSING_TABS,
            ][..],
        ),
    ] {
        give_keys_to_the_terminal(rig, masked);
        for name in names {
            for way in [Way::Return, Way::Tap] {
                let case = match way {
                    Way::Return => format!("pal/5.13: Return on {name}, masked {masked}"),
                    Way::Tap => format!("pal/5.14: a tap on {name}, masked {masked}"),
                };
                rig.received();
                rig.press_keys(if masked { "ctrl-b ?" } else { "cmd-shift-p" });
                rig.assert_palette(true, &case);
                let refusals = |rig: &mut Rig| {
                    let palette = |this: &Smoke, _: &gpui::App| this.actions.palette.refusals;
                    rig.view.read_with(rig.cx, palette)
                };
                let count = refusals(rig);
                let reason = try_disabled(rig, name, way, &case);
                // What the Simulator's test reads, where no notice is seen.
                if *name != MISSING_TABS || matches!(way, Way::Return) {
                    assert_eq!(refusals(rig), count + 1, "{case}: not counted");
                }
                let open = rig.painted("action-palette").is_some();
                let told = rig.painted(&format!("palette-notice-{reason}")).is_some();
                if open {
                    rig.close_palette();
                }
                assert_eq!(
                    rig.received_until_now(),
                    Received::default(),
                    "{case}: the host received something"
                );
                let after = rig.view.read_with(rig.cx, |this, _| Seen::of(this));
                assert_eq!(after, before, "{case}");
                assert!(open, "{case}: the palette closed");
                assert!(told, "{case}: the notice does not say {reason:?}");
            }
        }
    }
    let Peer::Herdr2(host, _) = &rig.peer else {
        panic!("a Herdr 2 host")
    };
    assert_eq!(host.doc().sets().len(), 0, "pal/5.13 pal/5.14: a write");
}

/// The one row of the numbered tabs that do not exist.
const MISSING_TABS: &str = "the missing tabs";

/// Chooses a disabled row and returns the text the notice owes.
#[track_caller]
fn try_disabled(rig: &mut Rig, name: &str, way: Way, case: &str) -> String {
    let (selector, reason) = if name == MISSING_TABS {
        if let Way::Return = way {
            for _ in 0..ROWS.len() {
                let selected = rig.view.read_with(rig.cx, |this, _| {
                    this.actions
                        .palette
                        .session
                        .as_ref()
                        .map(|session| format!("{:?}", session.selected))
                });
                if selected.as_deref() == Some("Some(MissingTabs(2))") {
                    break;
                }
                rig.press_keys("down");
            }
        }
        (
            "palette-missing-tabs-Only 1 tabs here".to_owned(),
            match way {
                Way::Return => "Tab 2 is missing; 1 tabs here".to_owned(),
                Way::Tap => "Only 1 tabs here".to_owned(),
            },
        )
    } else {
        rig.find_row(name);
        let (label, reason) = rig.view.read_with(rig.cx, |this, _| {
            this.palette_catalog()
                .into_iter()
                .find(|row| row.info.name == name)
                .map(|row| (row.label, row.reason))
                .unwrap_or_else(|| panic!("{case}: no row"))
        });
        let reason = reason.unwrap_or_else(|| panic!("{case}: the row can run"));
        (format!("palette-row-{name}"), format!("{label}: {reason}"))
    };
    match way {
        Way::Return => rig.press_keys("enter"),
        Way::Tap => rig.click_on(&selector),
    }
    reason
}
