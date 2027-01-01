//! What the palette draws and what a tap on it does, on both hosts.
use super::{
    super::model::{BrowseRow, Selection, browse},
    row_color,
};
use crate::{
    actions::availability_tests::rig::{PATIENCE, Received, Rig, Sidebar},
    shell::style::color,
};
use gpui::{Hsla, Pixels, TestAppContext, point, px, rgb};
use std::time::{Duration, Instant};

const TWO_SPACES: &str = include_str!("../../fixtures/herdr-app/two-spaces.json");

fn hosts() -> [(bool, &'static str); 2] {
    [(false, "Herdr 1"), (true, "Herdr 2")]
}

fn tabs(rig: &mut Rig) -> usize {
    rig.view.update(rig.cx, |this, _| {
        if this.terminal.core_mode {
            this.core_tabs().len()
        } else {
            crate::board::snapshot(&this.terminal.live).map_or(0, |shown| {
                shown
                    .tabs
                    .iter()
                    .filter(|tab| Some(&tab.workspace_id) == shown.focused_workspace_id.as_ref())
                    .count()
            })
        }
    })
}

fn panes(rig: &mut Rig) -> usize {
    rig.view.update(rig.cx, |this, _| {
        if this.terminal.core_mode {
            this.core_tabs()
                .iter()
                .find(|tab| tab.active)
                .map_or(0, |tab| tab.panes.len())
        } else {
            crate::board::snapshot(&this.terminal.live).map_or(0, |shown| shown.panes.len())
        }
    })
}

/// pal/1.2, pal/1.3 (Herdr 1), pal/1.8 and pal/1.9 (Herdr 2).
#[gpui::test]
fn native_menu_palette_names_its_host_and_draws_its_rows(cx: &mut TestAppContext) {
    for (herdr2, kind) in hosts() {
        let (chip, list) = if herdr2 {
            ("pal/1.8", "pal/1.9")
        } else {
            ("pal/1.2", "pal/1.3")
        };
        let mut rig = Rig::on(cx, herdr2);
        rig.choose_in_menu("command_palette");
        rig.assert_palette(true, &format!("{list}: the OS menu's Command Palette"));
        let panel = rig
            .painted("action-palette")
            .unwrap_or_else(|| panic!("{chip}: no panel"));
        for (_, other) in hosts() {
            let drawn = rig.painted(&format!("palette-host-{other}"));
            assert_eq!(
                drawn.is_some_and(|at| at.size.width > px(0.) && panel.contains(&at.center())),
                other == kind,
                "{chip}: over {kind} the host chip {other} is at {drawn:?}"
            );
        }
        let (names, viewport) = rig.view.read_with(rig.cx, |this, _| {
            let rows = this.palette_catalog();
            let names = browse(&rows)
                .into_iter()
                .filter_map(|(_, row)| match row {
                    BrowseRow::Command(index) => {
                        let row = &rows[index];
                        let off = if row.available { "" } else { "⊘ " };
                        Some((row.info.name, format!("palette-label-{off}{}", row.label)))
                    }
                    BrowseRow::MissingTabs { .. } => None,
                })
                .collect::<Vec<_>>();
            let viewport = this
                .actions
                .palette
                .session
                .as_ref()
                .map(|session| session.scroll.bounds());
            (names, viewport.unwrap_or_default())
        });
        assert!(names.len() > 25, "{list}: only {names:?}");
        let mut above = None::<Pixels>;
        for (name, label) in names {
            let row = rig
                .painted(&format!("palette-row-{name}"))
                .unwrap_or_else(|| panic!("{list}: {kind} draws no row for {name}"));
            assert!(row.size.height >= px(44.), "{list}: {name}: {row:?}");
            let label = rig.painted(&label);
            assert!(
                label.is_some_and(|at| at.size.height > px(0.) && row.contains(&at.center())),
                "{list}: {name} draws its name at {label:?}, its row at {row:?}"
            );
            match above {
                None => assert!(
                    viewport.contains(&row.center()) && row.top() >= viewport.top(),
                    "{list}: the first row {name} {row:?} is outside {viewport:?}"
                ),
                Some(above) => assert!(row.top() >= above, "{list}: {name} overlaps"),
            }
            above = Some(row.bottom());
        }
    }
}

/// pal/5.8 and pal/5.24.
#[gpui::test]
fn the_missing_tabs_are_one_row_with_the_count(cx: &mut TestAppContext) {
    let mut rig = Rig::on(cx, true);
    let rig = &mut rig;
    for count in [1, 3, 8] {
        while tabs(rig) < count {
            let more = tabs(rig) + 1;
            rig.press_shortcut("new_tab");
            rig.pump("New Tab", |this| this.core_tabs().len() == more);
            rig.ready();
        }
        rig.open_palette("pal/5.8");
        for number in 1..=9 {
            assert_eq!(
                rig.painted(&format!("palette-row-focus_tab_{number}"))
                    .is_some(),
                number <= count,
                "pal/5.8: {count} tabs: a row of its own for Tab {number}"
            );
        }
        let folded = (0..=9)
            .filter(|named| {
                rig.painted(&format!("palette-missing-tabs-Only {named} tabs here"))
                    .is_some()
            })
            .collect::<Vec<_>>();
        assert_eq!(folded, [count], "pal/5.24: {count} tabs: the count drawn");
        // The arrows go once around the list and meet the row once.
        let steps = rig
            .view
            .read_with(rig.cx, |this, _| browse(&this.palette_catalog()).len());
        let mut met = 0;
        for _ in 0..steps {
            met += rig.view.read_with(rig.cx, |this, _| {
                usize::from(matches!(
                    this.actions
                        .palette
                        .session
                        .as_ref()
                        .and_then(|session| session.selected),
                    Some(Selection::MissingTabs(_))
                ))
            });
            rig.press_keys("down");
        }
        assert_eq!(met, 1, "pal/5.8: {count} tabs: arrows stop on the row");
        rig.close_palette();
        rig.ready();
    }
}

/// dc-p7/4.5 and dc-p7/4.6.
#[gpui::test]
fn a_tapped_row_runs_its_command_and_a_grey_one_looks_grey(cx: &mut TestAppContext) {
    for (herdr2, kind) in hosts() {
        let mut rig = Rig::on(cx, herdr2);
        let rig = &mut rig;
        for (name, request, more_tabs, more_panes) in [
            ("split_right", "pane.split", 0, 1),
            ("new_tab", "tab.create", 1, 0),
            ("toggle_sidebar", "", 0, 0),
        ] {
            let case = format!("dc-p7/4.5: a tap on {name}, {kind}");
            let (tabs_before, panes_before) = (tabs(rig), panes(rig));
            let sidebar = rig.sidebar();
            rig.received();
            rig.open_palette(&case);
            rig.find_row(name);
            rig.click_on(&format!("palette-row-{name}"));
            rig.assert_palette(false, &case);
            if more_tabs + more_panes > 0 {
                let deadline = Instant::now() + PATIENCE;
                while (tabs(rig), panes(rig)) == (tabs_before, panes_before)
                    && Instant::now() < deadline
                {
                    rig.pump("one poll", |_| true);
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            let received = rig.received_until_now();
            // Herdr 2 starts a terminal for either; its tab is the iPad's.
            let request = match (herdr2, request) {
                (true, "") | (false, "") => None,
                (true, _) => Some("terminal.run"),
                (false, request) => Some(request),
            };
            let sent = received
                .requests
                .iter()
                .filter(|sent| !herdr2 || *sent == "terminal.run")
                .map(String::as_str)
                .collect::<Vec<_>>();
            assert_eq!(sent, request.as_slice(), "{case}: requests");
            assert_eq!(received.typed, "", "{case}: the terminal received");
            assert_eq!(tabs(rig), tabs_before + more_tabs, "{case}: tabs");
            if more_tabs == 0 {
                assert_eq!(panes(rig), panes_before + more_panes, "{case}: panes");
            }
            let flipped = if name == "toggle_sidebar" {
                sidebar.other()
            } else {
                sidebar
            };
            assert_eq!(rig.sidebar(), flipped, "{case}: the sidebar");
        }
        if herdr2 {
            continue;
        }
        for (name, available) in [
            ("focus_tab_9", false),
            ("resize_mode", false),
            ("find", false),
            ("new_tab", true),
        ] {
            let case = format!("dc-p7/4.6: {name} on {kind}");
            rig.open_palette(&case);
            rig.find_row(name);
            let row = rig
                .painted(&format!("palette-row-{name}"))
                .unwrap_or_else(|| panic!("{case}: not drawn"));
            // The strike-through of a key takes the text colour of its row.
            let struck = rig.cx.update(|window, _| {
                let scale = window.scale_factor();
                window
                    .painted_underlines()
                    .into_iter()
                    .filter(|line| row.scale(scale).contains(&line.bounds.center()))
                    .map(|line| line.color)
                    .collect::<Vec<_>>()
            });
            if available {
                assert!(struck.is_empty(), "{case}: struck out in {struck:?}");
            } else {
                assert_eq!(struck, [Hsla::from(rgb(color::MUTED))], "{case}");
            }
            rig.close_palette();
            rig.ready();
        }
    }
    let grey = |color: u32| {
        let color = rgb(color);
        (color.r + color.g + color.b, color.b - color.r)
    };
    assert_eq!(row_color(true), color::TEXT, "dc-p7/4.6: a row that runs");
    assert_eq!(row_color(false), color::MUTED, "dc-p7/4.6: one that cannot");
    assert!(
        grey(color::MUTED).0 < grey(color::TEXT).0 - 0.3 && grey(color::MUTED).1 < 0.1,
        "dc-p7/4.6: the muted colour is a darker grey"
    );
}

/// What a tap behind the palette could change.
#[derive(Debug, PartialEq)]
struct Behind {
    space: Option<String>,
    tab: Option<String>,
    pane: Option<String>,
    sidebar: Sidebar,
    menus: [bool; 4],
    selection: bool,
    link_card: bool,
}

fn behind(rig: &mut Rig) -> Behind {
    let sidebar = rig.sidebar();
    let menus = [
        "shell-overflow-menu",
        "shell-space-picker",
        "sidebar-agent-menu",
        "rail-row-menu",
    ]
    .map(|menu| rig.painted(menu).is_some());
    rig.view.update(rig.cx, |this, _| {
        let shown = crate::board::snapshot(&this.terminal.live);
        let core = crate::actions::current_core_session(&this.terminal);
        let active = core
            .as_ref()
            .and_then(|row| row.tabs.iter().find(|tab| tab.active));
        Behind {
            space: match &core {
                Some(row) => row.doc.as_ref().and_then(|doc| doc.selected.clone()),
                None => shown.and_then(|shown| shown.focused_workspace_id.clone()),
            },
            tab: match active {
                Some(tab) => Some(tab.id.clone()),
                None => shown.and_then(|shown| shown.focused_tab_id.clone()),
            },
            pane: match active {
                Some(tab) => tab.panes.get(tab.focused_pane).cloned(),
                None => shown.and_then(|shown| shown.focused_pane_id.clone()),
            },
            sidebar,
            menus,
            selection: this.handoff.selection.is_some() || this.handoff.select_mode,
            link_card: this.terminal.url_actions.card.is_some(),
        }
    })
}

/// pal/4.9 (Herdr 1) and pal/4.22 (Herdr 2).
#[gpui::test]
fn the_closing_tap_does_nothing_behind_the_backdrop(cx: &mut TestAppContext) {
    for (herdr2, kind) in hosts() {
        let item = if herdr2 { "pal/4.22" } else { "pal/4.9" };
        let mut rig = if herdr2 {
            Rig::herdr2(cx, Some((TWO_SPACES, &["t1", "t2", "t30"])), 1200.)
        } else {
            let mut rig = Rig::on(cx, false);
            // A second tab; the first one is the other tab.
            rig.press_shortcut("new_tab");
            rig.pump("New Tab", |this| {
                crate::board::snapshot(&this.terminal.live)
                    .is_some_and(|shown| shown.focused_tab_id.as_deref() == Some("w1:t3"))
            });
            rig.ready();
            rig
        };
        let rig = &mut rig;
        let (tab, space) = if herdr2 {
            (
                "shell-tab-1",
                "sidebar-core-space-rig-default\0sp00000000000000000000000000000016",
            )
        } else {
            ("shell-tab-0", "sidebar-space-rig-w2")
        };
        for target in [tab, space, "a terminal cell"] {
            let case = format!("{item}: a tap over {target}");
            let at = match rig.painted(target) {
                Some(bounds) => bounds.center(),
                None if target == "a terminal cell" => {
                    let grid = rig
                        .view
                        .read_with(rig.cx, |this, _| this.terminal.geometry.grid);
                    point(grid.right() - px(3.), grid.center().y)
                }
                None => panic!("{case}: {kind} does not draw it"),
            };
            rig.open_palette(&case);
            let panel = rig
                .painted("action-palette")
                .unwrap_or_else(|| panic!("{case}: no panel"));
            assert!(!panel.contains(&at), "{case}: the panel covers it");
            rig.received();
            let before = behind(rig);
            rig.click(at);
            rig.assert_palette(false, &case);
            // At once, for what typing ends, and when the host has answered.
            assert_eq!(behind(rig), before, "{case}: right after the tap");
            assert_eq!(
                rig.received_until_now(),
                Received::default(),
                "{case}: the host received something"
            );
            assert_eq!(behind(rig), before, "{case}");
        }
        // The same taps with no palette over them do change the view.
        let grid = rig
            .view
            .read_with(rig.cx, |this, _| this.terminal.geometry.grid);
        rig.click(point(grid.right() - px(3.), grid.center().y));
        assert!(
            behind(rig).selection,
            "{item}: without the palette a tap on the terminal does nothing either"
        );
        for target in [tab, space] {
            let before = behind(rig);
            rig.click_on(target);
            let deadline = Instant::now() + PATIENCE;
            loop {
                rig.pump("one poll", |_| true);
                let after = behind(rig);
                if (&after.space, &after.tab) != (&before.space, &before.tab) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "{item}: without the palette a tap on {target} does nothing either"
                );
            }
            rig.ready();
        }
    }
}

/// pal/8.2.
#[gpui::test]
fn the_footer_names_the_source_of_the_host_keys(cx: &mut TestAppContext) {
    const HOST: &str = "Shortcut style: Herdr prefix · keys from rig's Herdr config";
    const NONE: &str = "Shortcut style: Herdr prefix";
    // The config (being read, not readable, or its text), "Use server
    // keybindings", and the two texts: whose keys are in use, and what
    // default is.
    type State<'a> = (&'a str, Option<Option<&'a str>>, bool, &'a str, &'a str);
    let states: [State; 7] = [
        (
            "loaded",
            Some(Some("[keys]\nprefix = 'ctrl+a'\nnew_tab = 'alt+t'")),
            true,
            HOST,
            "",
        ),
        (
            "being read",
            None,
            true,
            NONE,
            "Reading host keybindings · Using default keys",
        ),
        (
            "not readable",
            Some(None),
            true,
            NONE,
            "Host keybindings unavailable · Using default keys",
        ),
        (
            "a prefix yebisu cannot use",
            Some(Some("[keys]\nprefix = 'cmd+a'\nnew_tab = 'alt+t'")),
            true,
            HOST,
            "Using default prefix ctrl+b",
        ),
        (
            "server keybindings off",
            Some(Some("[keys]\nprefix = 'ctrl+a'\nnew_tab = 'alt+t'")),
            false,
            HOST,
            "Using default chords",
        ),
        (
            "nothing of the config in use",
            Some(Some("[keys]\nprefix = 'cmd+a'\nnew_tab = 'alt+t'")),
            false,
            NONE,
            "Using default keys",
        ),
        (
            "a config without keys",
            Some(Some("theme = 'nord'")),
            true,
            NONE,
            "Using default keys",
        ),
    ];
    for (herdr2, kind) in hosts() {
        let mut rig = Rig::on(cx, herdr2);
        let rig = &mut rig;
        for (state, config, server, source, default) in states {
            let case = format!("pal/8.2: {kind}, {state}");
            rig.view.update(rig.cx, |this, _| {
                this.actions.herdr_prefix = true;
                this.actions.use_server_keybindings = server;
                this.actions.host_keys.set_test_read(&this.terminal, config);
            });
            rig.open_palette(&case);
            let panel = rig
                .painted("action-palette")
                .unwrap_or_else(|| panic!("{case}: no panel"));
            for text in states
                .iter()
                .flat_map(|(.., source, default)| [*source, *default])
                .filter(|text| !text.is_empty())
            {
                let at = rig.painted(&format!("palette-footer-{text}"));
                let wanted = text == source || text == default;
                assert_eq!(at.is_some(), wanted, "{case}: drawn: {text:?}");
                if let Some(at) = at {
                    assert!(
                        panel.contains(&at.origin) && at.bottom() <= panel.bottom(),
                        "{case}: {text:?} at {at:?} is outside {panel:?}"
                    );
                }
            }
            rig.close_palette();
            rig.ready();
        }
    }
}
