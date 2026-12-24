use crate::{actions, app::Smoke, native_menus::NativeCommand};
use gpui::{TestAppContext, px, size};
use sheprd_commands::Command;
use std::time::{Duration, Instant};

fn native_menu_opens(cx: &mut TestAppContext, core: bool) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let mut core_wire = None;
    let mut legacy_wire = None;
    if core {
        let Ok((backend, wire)) = crate::core_mock::recorded(false) else {
            panic!("core peer creation failed");
        };
        core_wire = Some(wire);
        view.update(cx, |this, cx| {
            this.select_host("private-core");
            this.connect_core_using(cx, move |_| Ok(backend));
        });
    } else {
        let Ok((client, wire)) = crate::mock_peer::connect_recorded(1) else {
            panic!("Herdr 1 peer creation failed");
        };
        legacy_wire = Some(wire);
        view.update(cx, |this, _| {
            this.select_host("sandbox");
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
        });
    }
    cx.update(|window, _| window.activate_window());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        cx.run_until_parked();
        let ready = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.poll_terminal(cx);
                this.refresh_terminal_input();
                this.terminal.live.connected
                    && this.terminal.live.surface.is_some()
                    && this.terminal.input.ready
            })
        });
        if ready {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "connected terminal input readiness timed out"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.install_native_menus(window, cx);
            let Some(name) = actions::catalog(&this.terminal)
                .into_iter()
                .find(|row| row.info.command == Command::Palette)
                .map(|row| row.info.name.to_owned())
            else {
                panic!("palette catalog row missing")
            };
            this.native_command_action(&NativeCommand::named(name), window, cx);
            assert!(
                !this.terminal.input.ready,
                "native menu action did not fence terminal input"
            );
            cx.notify();
        })
    });
    cx.run_until_parked();
    let Some(bounds) = cx.debug_bounds("action-palette") else {
        panic!("accepted native menu action has no visible palette");
    };
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "palette has empty bounds"
    );
    cx.simulate_input("palette-only-query");
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.install_native_menus(window, cx);
            let Some(name) = actions::catalog(&this.terminal)
                .into_iter()
                .find(|row| row.info.command == Command::Palette)
                .map(|row| row.info.name.to_owned())
            else {
                panic!("palette catalog row missing")
            };
            this.native_command_action(&NativeCommand::named(name), window, cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_none(),
        "second native menu selection did not close the palette"
    );
    let wire = match (core_wire, legacy_wire) {
        (Some(wire), None) => super::support::Wire::Core(wire),
        (None, Some(wire)) => super::support::Wire::Legacy(wire),
        _ => panic!("exactly one recorded peer required"),
    };
    super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
}

#[gpui::test]
fn native_menu_herdr1_positive_control(cx: &mut TestAppContext) {
    native_menu_opens(cx, false);
}

#[gpui::test]
fn native_menu_herdr2_reveals_palette(cx: &mut TestAppContext) {
    native_menu_opens(cx, true);
}

fn app_chord_opens(cx: &mut TestAppContext, core: bool, prefix: bool, chord: &str) {
    let (view, cx, wire) = super::support::connected(cx, core);
    view.update(cx, |this, _| this.actions.herdr_prefix = prefix);
    cx.simulate_keystrokes(chord);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_some(),
        "{chord}: missing painted overlay"
    );
    cx.simulate_input("palette-only-query");
    cx.run_until_parked();
    view.read_with(cx, |this, cx| {
        let Some(session) = this.actions.palette.session.as_ref() else {
            panic!("{chord}: missing session")
        };
        assert_eq!(session.field.read(cx).query(), Some("palette-only-query"));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_none(),
        "{chord}: Escape left overlay visible"
    );
    super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
}

#[gpui::test]
fn app_chords_open_both_hosts_and_styles(cx: &mut TestAppContext) {
    for core in [false, true] {
        for prefix in [false, true] {
            for chord in ["cmd-shift-p", "cmd-/"] {
                app_chord_opens(cx, core, prefix, chord);
            }
        }
    }
}

fn touch_entry_opens(cx: &mut TestAppContext, core: bool, overflow: bool) {
    let (view, cx, wire) = super::support::connected(cx, core);
    cx.run_until_parked();
    let selector = if overflow {
        "shell-more"
    } else {
        "shell-status-shortcuts"
    };
    let Some(control) = cx.debug_bounds(selector) else {
        panic!("{selector} not painted")
    };
    cx.simulate_click(control.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    if overflow {
        let Some(item) = cx.debug_bounds("shell-overflow-item-Command palette") else {
            panic!("overflow palette entry not painted")
        };
        cx.simulate_click(item.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }
    let Some(panel) = cx.debug_bounds("action-palette") else {
        panic!("touch entry did not paint palette")
    };
    assert!(panel.size.width > px(0.) && panel.size.height > px(0.));
    view.read_with(cx, |this, _| assert!(this.actions.palette.is_open()));
    cx.simulate_input("palette-only-query");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("action-palette").is_none());
    super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
}

#[gpui::test]
fn status_and_overflow_open_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        for overflow in [false, true] {
            touch_entry_opens(cx, core, overflow);
        }
    }
}

#[gpui::test]
fn native_menu_opens_visible_palette_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        native_menu_opens(cx, core);
    }
}

#[gpui::test]
fn ipad_command_shift_p_opens_visible_palette_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        app_chord_opens(cx, core, false, "cmd-shift-p");
    }
}

#[gpui::test]
fn prefix_command_shift_p_opens_visible_palette_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        app_chord_opens(cx, core, true, "cmd-shift-p");
    }
}

#[gpui::test]
fn overflow_opens_visible_palette_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        touch_entry_opens(cx, core, true);
    }
}

#[gpui::test]
fn status_bar_path_opens_visible_palette_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        touch_entry_opens(cx, core, false);
    }
}

#[gpui::test]
fn command_slash_follows_owner_decision_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        for prefix in [false, true] {
            app_chord_opens(cx, core, prefix, "cmd-/");
        }
    }
}

#[gpui::test]
fn pending_navigation_still_allows_local_palette_on_both_hosts(cx: &mut TestAppContext) {
    use crate::board::{Navigation, Target};
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal.navigating = Some(Navigation {
                    boot: "palette-test".into(),
                    revision: 1,
                    target: Target::Command,
                    request: "held".into(),
                });
                this.install_native_menus(window, cx);
                let Some(name) = actions::catalog(&this.terminal)
                    .into_iter()
                    .find(|row| row.info.command == Command::Palette)
                    .map(|row| row.info.name.to_owned())
                else {
                    panic!("missing Palette command")
                };
                this.native_command_action(&NativeCommand::named(name), window, cx);
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            assert!(
                this.terminal.navigating.is_some(),
                "fixture RPC was no longer pending"
            );
            let state = this.palette_qa(window);
            assert_eq!(state["open"], true, "pending RPC hid palette: {state}");
            assert_eq!(state["session"], state["painted_session"], "{state}");
            assert_eq!(state["field_focused"], true, "{state}");
        });
        assert!(!wire.observed_contains("palette-only-query"));
    }
}

#[gpui::test]
fn offline_local_palette_is_visible_on_both_hosts(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, wire) = super::support::connected(cx, core);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal.live.connected = false;
                let Ok(mut inbox) = this.terminal.link.inbox.try_lock() else {
                    panic!("peer state busy")
                };
                inbox.connected = false;
                drop(inbox);
                assert!(
                    this.toggle_palette(window, cx).is_ok(),
                    "local palette refused while offline"
                );
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let this = view.read(cx);
            assert!(
                !this.terminal.live.connected,
                "fixture reconnected before observation"
            );
            let state = this.palette_qa(window);
            assert_eq!(state["open"], true, "{state}");
            assert_eq!(state["session"], state["painted_session"], "{state}");
            assert_eq!(state["field_focused"], true, "{state}");
        });
        assert!(!wire.observed_contains("palette-only-query"));
    }
}

/// The palette's own chord closes it: repeating it never stacks a second
/// palette that would need an Escape of its own.
#[gpui::test]
fn issue_151_repeating_the_chord_never_stacks_palettes(cx: &mut TestAppContext) {
    for core in [false, true] {
        for chord in ["cmd-shift-p", "cmd-/"] {
            let (view, cx, wire) = super::support::connected(cx, core);
            for (turn, shown) in [true, false, true].into_iter().enumerate() {
                cx.simulate_keystrokes(chord);
                cx.run_until_parked();
                let painted = cx.debug_bounds("action-palette").is_some();
                assert_eq!(painted, shown, "{chord} {core} press {turn}");
                if !shown {
                    // What UIKit does when the field is gone.
                    view.update(cx, |this, _| this.controlled_text_retirement());
                    for _ in 0..3 {
                        view.update(cx, |this, cx| {
                            this.poll_terminal(cx);
                            cx.notify();
                        });
                        cx.run_until_parked();
                    }
                    cx.update(|window, cx| {
                        let focus = &view.read(cx).terminal_focus;
                        assert!(focus.is_focused(window), "{chord} {core}");
                    });
                }
            }
            cx.simulate_input("palette-only-query");
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert!(cx.debug_bounds("action-palette").is_none(), "{chord}");
            super::support::assert_fresh_input(&view, cx, &wire, "palette-only-query");
        }
    }
}
