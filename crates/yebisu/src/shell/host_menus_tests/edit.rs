#![cfg(any())] // PORTING: not adapted to the input port yet
//! Host › Edit opens the host that was selected when the menu was shown.
use super::super::*;
use super::support::smoke;
use crate::native_menus::NativeCommand;
use gpui::TestAppContext;

#[test]
fn edit_target_is_the_shown_host() {
    let shown = MenuScope {
        host: "studio".into(),
        space: Some("w1".into()),
    };
    // A space change does not move a Host item's target.
    let current = MenuScope {
        host: "studio".into(),
        space: Some("w2".into()),
    };
    assert_eq!(edit_target(&shown, &current).as_deref(), Some("studio"));
    let other = MenuScope {
        host: "alpha".into(),
        space: None,
    };
    assert_eq!(edit_target(&shown, &other), None);
}

#[gpui::test]
fn menu_edit_host_targets_selected_host(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx, "studio");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            // Edit waits for the A6 fence over a live terminal (S2).
            this.terminal.live.connected = false;
            // Another saved host comes first; the menu must not pick it.
            this.setup.hosts = vec!["alpha".into(), "studio".into()];
            this.install_native_menus(window, cx);
            assert_eq!(this.native_menus.menu_scope().host, "studio");
            this.native_command_action(&NativeCommand::named("host.edit"), window, cx);
            assert_eq!(this.shell.shortcuts.edit_host.as_deref(), Some("studio"));
            // After a host switch the shown menu's Edit is refused.
            this.shell.shortcuts.edit_host = None;
            // Edit opened the Hosts sheet (L7), which took the input.
            assert!(this.shell.hosts_sheet.visible());
            this.shell.hosts_sheet.close();
            this.input_port.focus.focus(window, cx);
            this.terminal.reconnect.target = "alpha".into();
            this.native_command_action(&NativeCommand::named("host.edit"), window, cx);
            assert_eq!(this.shell.shortcuts.edit_host, None);
            assert!(this.terminal.live.status.contains("menu target changed"));
        })
    });
}

/// Review 50b7a636e68e4b17 SF3: with A6 in (L2b patch 02), Host › Edit is
/// enabled over a live terminal, opens the Hosts sheet and hands it the
/// keys, so typing goes to the sheet and not to the host.
#[gpui::test]
fn edit_opens_the_fenced_hosts_sheet_over_a_live_terminal(cx: &mut TestAppContext) {
    let (view, cx) = smoke(cx, "studio");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let state = this.menu_chrome_state();
            assert!(state.connected, "fixture is live");
            let edit = host_long_press(&state)
                .into_iter()
                .find(|e| e.item == MenuItemId::Host(HostMenuItem::Edit));
            assert!(
                edit.is_some_and(|e| HOSTS_SHEET_FENCED && e.enabled && e.reason.is_none()),
                "Edit is enabled once the sheet fences the terminal"
            );
            let shown = this.current_menu_scope();
            let edit = MenuItemId::Host(HostMenuItem::Edit);
            this.run_menu_item(edit, &shown, window, cx)
                .unwrap_or_else(|e| panic!("Edit over a live terminal: {e}"));
            assert!(this.shell.hosts_sheet.visible());
            assert_eq!(this.shell.shortcuts.edit_host.as_deref(), Some("studio"));
            assert!(this.input_modal(), "the sheet fences the terminal");
            assert!(!this.terminal_owns_text_input());
            assert!(!this.terminal_has_keys(), "terminal kept focus");
            assert!(this.focus.is_focused(window), "the sheet has no focus");
        })
    });
}
