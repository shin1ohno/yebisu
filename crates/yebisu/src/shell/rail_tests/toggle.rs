use crate::{
    actions::catalog,
    app::Smoke,
    shell::rail::{SidebarMode, expand_unavailable, sidebar_mode},
};
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, px, size};
use sheprd_commands::Command;

#[gpui::test]
fn toggle_sidebar_switches_rail(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        assert_eq!(this.sidebar_user_mode(), SidebarMode::Full);
        assert_eq!(
            sidebar_mode(1376.0, this.sidebar_user_mode()),
            SidebarMode::Full
        );
        // Command-B and the sidebar button: 300 to 72.
        this.toggle_sidebar();
        assert_eq!(this.sidebar_user_mode(), SidebarMode::Rail);
        assert_eq!(
            sidebar_mode(1376.0, this.sidebar_user_mode()),
            SidebarMode::Rail
        );
        // The saved flag is the same state, so a restart keeps the rail.
        assert!(this.actions.board_hidden);
        // And back, 72 to 300.
        this.toggle_sidebar();
        assert_eq!(this.sidebar_user_mode(), SidebarMode::Full);
        assert_eq!(
            sidebar_mode(1376.0, this.sidebar_user_mode()),
            SidebarMode::Full
        );
        assert_eq!(
            sidebar_mode(480.0, this.sidebar_user_mode()),
            SidebarMode::Rail
        );
    });
}

#[gpui::test]
fn expand_sets_full_and_is_off_while_the_width_forces_the_rail(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        // The user chose the rail: expand sets 300, it does not flip.
        this.actions.board_hidden = true;
        assert!(this.expand_sidebar());
        assert!(!this.actions.board_hidden);
        assert!(this.expand_sidebar());
        assert!(!this.actions.board_hidden, "a second tap stays at 300");
        // The window forces the rail (the user wants 300, the frame is
        // collapsed): the button is off and nothing is saved.
        this.shell.frame.sidebar_collapsed = true;
        assert!(this.sidebar_forced_rail());
        assert_eq!(
            expand_unavailable(this.sidebar_user_mode(), true),
            Some("Window too narrow")
        );
        assert!(!this.expand_sidebar());
        this.toggle_sidebar();
        assert!(
            !this.actions.board_hidden,
            "Command-B cannot change what the width forces"
        );
        // With the rail chosen by the user, the width is not the reason.
        this.actions.board_hidden = true;
        assert!(!this.sidebar_forced_rail());
        assert_eq!(expand_unavailable(this.sidebar_user_mode(), true), None);
        assert!(this.expand_sidebar());
        assert!(!this.actions.board_hidden);
    });
}

#[gpui::test]
fn toggle_sidebar_stays_local_command(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        // PR 44's oracle: no host, no snapshot, no link; the command still
        // runs because it never leaves the app.
        this.terminal.open = true;
        assert!(!this.terminal.live.connected);
        let entry = catalog(&this.terminal)
            .into_iter()
            .find(|a| a.info.command == Command::ToggleSidebar);
        assert!(entry.is_some_and(|a| a.available));
        assert!(this.terminal.link.handle.is_none());
        assert!(this.run_action(Command::ToggleSidebar).is_ok());
        assert_eq!(this.sidebar_user_mode(), SidebarMode::Rail);
        assert!(this.terminal.navigating.is_none());
        assert!(this.terminal.live.pending_request.is_none());
        // Command Palette is the other local command and is untouched.
        assert!(!this.actions.palette.is_open());
    });
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
}

/// herdr-app #456: the key folds the sidebar to its rail, not away, and the
/// same key opens it again at the width it had.
#[gpui::test]
fn issue_456_a_key_folds_the_sidebar_to_its_rail_and_back(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = crate::shell::search::tests::terminal(cx);
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            cx.notify();
        })
    });
    cx.run_until_parked();
    // The catalog's own binding on this platform; an iPad has Command-B.
    let key = view.read_with(cx, |this, _| {
        let row = catalog(&this.terminal)
            .into_iter()
            .find(|row| row.info.command == Command::ToggleSidebar);
        row.map_or("", |row| row.shortcuts[0])
    });
    let mode = |cx: &mut VisualTestContext| view.read_with(cx, |this, _| this.sidebar_user_mode());
    let full = bounds(cx, "shell-terminal");
    assert!(cx.debug_bounds("rail-expand").is_none());
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
    assert_eq!(mode(cx), SidebarMode::Rail);
    assert!(bounds(cx, "rail-item-0").size.width > px(0.));
    let expand = bounds(cx, "rail-expand");
    let folded = bounds(cx, "shell-terminal");
    assert!(expand.right() <= folded.left(), "the rail has its own room");
    assert!(folded.left() < full.left(), "the terminal got the rest");
    cx.simulate_keystrokes(key);
    cx.run_until_parked();
    assert_eq!(mode(cx), SidebarMode::Full);
    assert!(cx.debug_bounds("rail-expand").is_none());
    assert_eq!(bounds(cx, "shell-terminal"), full);
}

/// herdr-app #245: a folded sidebar opens again with one tap or click on a
/// button that is there to see.
#[gpui::test]
fn issue_245_a_tap_on_the_rails_button_opens_the_sidebar_again(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.select_host("pro-dev");
        this.toggle_sidebar();
        cx.notify();
    });
    cx.run_until_parked();
    let button = bounds(cx, "rail-expand");
    assert!(button.size.width >= px(44.) && button.size.height >= px(44.));
    assert!(button.left() >= px(0.) && button.bottom() <= px(1032.));
    cx.simulate_click(button.center(), Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert_eq!(this.sidebar_user_mode(), SidebarMode::Full);
        assert!(!this.actions.board_hidden);
    });
    assert!(cx.debug_bounds("rail-expand").is_none());
    assert!(cx.debug_bounds("shell-sidebar-toggle").is_some());
}
