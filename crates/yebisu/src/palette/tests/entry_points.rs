use super::support::{assert_fresh_input, connected, field, on};
use crate::{actions, app::Smoke, native_menus::NativeCommand};
use gpui::{TestAppContext, px};
use sheprd_commands::Command;

fn choose_palette(this: &mut Smoke, window: &mut gpui::Window, cx: &mut gpui::Context<Smoke>) {
    this.install_native_menus(window, cx);
    let row = actions::catalog(&this.terminal)
        .into_iter()
        .find(|row| row.info.command == Command::Palette)
        .unwrap_or_else(|| panic!("palette catalog row missing"));
    this.native_command_action(&NativeCommand::named(row.info.name.to_owned()), window, cx);
    cx.notify();
}

fn native_menu_opens(cx: &mut TestAppContext, core: bool) {
    let (view, cx, wire) = connected(cx, core);
    on(&view, cx, |this, window, cx| {
        choose_palette(this, window, cx);
        assert!(
            !this.terminal_has_keys(),
            "native menu action left the keys with the terminal"
        );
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
    on(&view, cx, choose_palette);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_none(),
        "second native menu selection did not close the palette"
    );
    assert_fresh_input(&view, cx, &wire, "palette-only-query");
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
    let (view, cx, wire) = connected(cx, core);
    view.update(cx, |this, _| this.actions.herdr_prefix = prefix);
    cx.simulate_keystrokes(chord);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_some(),
        "{chord}: missing painted overlay"
    );
    cx.simulate_input("palette-only-query");
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert_eq!(field(this).text(), "palette-only-query", "{chord}");
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_none(),
        "{chord}: Escape left overlay visible"
    );
    assert_fresh_input(&view, cx, &wire, "palette-only-query");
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
    let (view, cx, wire) = connected(cx, core);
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
    assert_fresh_input(&view, cx, &wire, "palette-only-query");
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
        let (view, cx, wire) = connected(cx, core);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal.navigating = Some(Navigation {
                    boot: "palette-test".into(),
                    revision: 1,
                    target: Target::Command,
                    request: "held".into(),
                });
                choose_palette(this, window, cx);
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
        let (view, cx, wire) = connected(cx, core);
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
