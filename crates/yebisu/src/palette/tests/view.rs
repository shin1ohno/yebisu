use crate::app::Smoke;
use gpui::{TestAppContext, px, size};
use std::time::{Duration, Instant};

#[gpui::test]
fn overlay_preserves_terminal_geometry_and_publishes_paint(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1366.), px(1024.)));
    let Ok((client, _wire)) = crate::mock_peer::connect_recorded(1) else {
        panic!("peer unavailable")
    };
    view.update(cx, |this, _| {
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    cx.update(|window, _| window.activate_window());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.terminal.live.connected && this.terminal.live.surface.is_some()
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "terminal readiness timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    let before = cx.debug_bounds("terminal-input");
    assert!(before.is_some(), "terminal was not painted");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            assert!(this.toggle_palette(window, cx).is_ok());
        })
    });
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("terminal-input"), before);
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(state["open"], true);
        assert_eq!(state["session"], state["painted_session"]);
        for name in ["panel_bounds", "field_bounds", "selected_bounds"] {
            let Some(bounds) = state[name].as_array() else {
                panic!("missing painted {name}: {state}")
            };
            assert!(bounds[2].as_f64().is_some_and(|value| value > 0.));
            assert!(bounds[3].as_f64().is_some_and(|value| value > 0.));
        }
        assert_eq!(state["field_focused"], true);
    });
    let insets_before = view.read_with(cx, |this, _| this.shell.fit.insets.clone());
    view.update(cx, |this, cx| {
        this.shell.fit.insets = Some(gpui::WindowInsets {
            ime: gpui::Edges {
                bottom: px(400.),
                ..Default::default()
            },
            ..Default::default()
        });
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        let Some(bounds) = state["panel_bounds"].as_array() else {
            panic!("panel not painted with keyboard")
        };
        let Some(top) = bounds[1].as_f64() else {
            panic!("panel top missing")
        };
        let Some(height) = bounds[3].as_f64() else {
            panic!("panel height missing")
        };
        assert!(
            top + height <= 624.,
            "panel overlaps docked keyboard: {state}"
        );
    });
    view.update(cx, |this, cx| {
        this.shell.fit.insets = insets_before;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_palette(window, cx)));
    cx.run_until_parked();
    assert_eq!(
        cx.debug_bounds("terminal-input"),
        before,
        "terminal changed after palette close"
    );
}

#[gpui::test]
fn outside_and_close_button_retire_palette(cx: &mut TestAppContext) {
    for core in [false, true] {
        for outside in [false, true] {
            let (view, cx, wire) = super::support::connected(cx, core);
            cx.simulate_keystrokes("cmd-shift-p");
            cx.run_until_parked();
            let Some(field) = cx.debug_bounds("palette-field") else {
                panic!("palette field not painted")
            };
            cx.simulate_click(field.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("action-palette").is_some(),
                "inside click closed palette"
            );
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(
                    state["field_focused"], true,
                    "inside click stole field focus: {state}"
                );
            });
            let at = if outside {
                let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
                let Some(panel) = cx.debug_bounds("action-palette") else {
                    panic!("missing panel")
                };
                let at = gpui::point(grid.right() - px(3.), grid.center().y);
                assert!(
                    grid.contains(&at) && !panel.contains(&at),
                    "outside point must be on the terminal: {at:?} {grid:?} {panel:?}"
                );
                at
            } else {
                let Some(close) = cx.debug_bounds("palette-close") else {
                    panic!("close button not painted")
                };
                assert!(close.size.height >= px(44.));
                close.center()
            };
            cx.simulate_click(at, gpui::Modifiers::none());
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("action-palette").is_none(),
                "close path left palette visible"
            );
            view.read_with(cx, |this, _| {
                assert!(!this.actions.palette.is_open());
                assert!(
                    this.handoff.selection.is_none(),
                    "backdrop press reached terminal selection"
                );
            });
            super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
        }
    }
}

#[gpui::test]
fn disabled_row_stays_visible_and_explains_its_reason(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let Some(first_row) = cx.debug_bounds("palette-row-new_tab") else {
            panic!("first command row not painted")
        };
        assert!(
            first_row.size.height >= px(44.),
            "single-line command row is too small"
        );
        cx.simulate_input("Tab 9");
        cx.run_until_parked();
        let (name, reason) = view.read_with(cx, |this, _| {
            let rows = this.palette_catalog();
            let Some(row) = rows
                .iter()
                .find(|row| row.info.command == sheprd_commands::Command::TabNumber(9))
            else {
                panic!("Tab 9 missing from catalog")
            };
            assert!(!row.available);
            let Some(reason) = row.reason.clone() else {
                panic!("disabled row has no reason")
            };
            (row.info.name, reason)
        });
        assert_eq!(name, "focus_tab_9");
        let Some(row) = cx.debug_bounds("palette-row-focus_tab_9") else {
            panic!("disabled row not painted")
        };
        assert!(row.size.height >= px(44.));
        assert!(
            cx.debug_bounds("palette-reason-focus_tab_9").is_some(),
            "disabled reason was not painted"
        );
        cx.simulate_click(row.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            let Some(session) = this.actions.palette.session.as_ref() else {
                panic!("disabled row closed palette")
            };
            assert!(
                session
                    .notice
                    .as_deref()
                    .is_some_and(|notice| notice.contains(&reason))
            );
        });
        assert!(!wire.observed_contains("Tab 9"));
    }
}

#[gpui::test]
fn palette_paints_loaded_host_shortcut_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _) = super::support::connected(cx, core);
        view.update(cx, |this, _| {
            this.actions.herdr_prefix = true;
            this.actions.host_keys.set_test_config(
                &this.terminal,
                "[keys]\nprefix = 'ctrl+a'\nnew_tab = ['prefix+c', 'alt+t']",
            );
        });
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("palette-keycap-new_tab-ctrl+a c / alt+t")
                .is_some(),
            "loaded host shortcut was not painted for core={core}"
        );
    }
}

#[gpui::test]
fn palette_controls_remain_inside_usable_viewport(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = super::support::connected(cx, core);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        for (width, height) in [(1366., 1024.), (500., 720.), (1024., 768.), (340., 600.)] {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let Some(panel) = cx.debug_bounds("action-palette") else {
                panic!("panel missing at {width}x{height}")
            };
            assert!(
                panel.left() >= px(16.) && panel.right() <= px(width - 16.),
                "{panel:?}"
            );
            assert!(
                panel.top() >= px(16.) && panel.bottom() <= px(height - 16.),
                "{panel:?}"
            );
            for selector in ["palette-field", "palette-close", "palette-settings"] {
                let Some(control) = cx.debug_bounds(selector) else {
                    panic!("{selector} missing at {width}x{height}")
                };
                assert!(
                    control.top() >= panel.top() && control.bottom() <= panel.bottom(),
                    "{selector}: {control:?} / {panel:?}"
                );
                assert!(control.size.height >= px(44.), "{selector}: {control:?}");
            }
            view.read_with(cx, |this, _| assert!(this.actions.palette.is_open()));
        }
    }
}

/// App Store review 8293375600: the palette opens the telnet tab its text
/// names, and says what an incomplete text needs.
#[gpui::test]
fn review_8293375600_typing_telnet_and_an_address_opens_its_tab(cx: &mut TestAppContext) {
    for (core, text) in [
        (true, "telnet 10.0.0.5 2323"),
        (false, "telnet 10.0.0.5"),
        (true, "telnet -l"),
    ] {
        let (view, cx, _wire) = super::support::connected(cx, core);
        let tabs = |cx: &mut gpui::VisualTestContext| {
            view.read_with(cx, |this, _| {
                let core = this.terminal.core.as_ref()?;
                let sessions = core.sessions(this.terminal.live.input_epoch);
                Some(sessions.first()?.tabs.len())
            })
        };
        let before = tabs(cx);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        cx.simulate_input(text);
        cx.run_until_parked();
        let offered = cx.debug_bounds("palette-telnet");
        assert_eq!(offered.is_some(), !text.contains('-'), "{text}");
        assert_eq!(
            super::super::telnet::usage(text).is_some(),
            text.contains('-')
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let notice = view.read_with(cx, |this, _| {
            let session = this.actions.palette.session.as_ref()?;
            session.notice.clone()
        });
        if core && offered.is_some() {
            assert!(cx.debug_bounds("action-palette").is_none(), "{notice:?}");
            let deadline = Instant::now() + Duration::from_secs(5);
            while tabs(cx) == before {
                assert!(Instant::now() < deadline, "no new tab");
                std::thread::sleep(Duration::from_millis(5));
                view.update(cx, |this, cx| this.poll_terminal(cx));
                cx.run_until_parked();
            }
        } else {
            assert_eq!(tabs(cx), before);
            if !core {
                assert!(notice.is_some_and(|text| text.contains("Herdr 2")));
            }
        }
    }
}

/// #1308: a prefix chord is painted as its two strokes, `ctrl+b w`, never
/// split at another place.
#[gpui::test]
fn issue_1308_a_prefix_chord_is_painted_as_two_strokes(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = super::support::connected(cx, core);
        view.update(cx, |this, _| {
            this.actions.herdr_prefix = true;
            this.actions.host_keys.set_test_config(
                &this.terminal,
                "[keys]\nprefix = 'ctrl+b'\nsplit_vertical = 'prefix+w'",
            );
        });
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        let row = cx.debug_bounds("palette-row-split_right");
        let keycap = cx.debug_bounds("palette-keycap-split_right-ctrl+b w");
        let (Some(row), Some(keycap)) = (row, keycap) else {
            panic!("Herdr 2 {core}: row {row:?}, keycap {keycap:?}");
        };
        assert!(row.contains(&keycap.center()), "Herdr 2: {core}");
        for part in ["ctrl", "ctrl+b", "w", "b w"] {
            let selector: &'static str = format!("palette-keycap-split_right-{part}").leak();
            assert!(cx.debug_bounds(selector).is_none(), "{part} alone");
        }
    }
}
