//! The sidebar over the terminals (`rail/drawer.rs`), through the real frame
//! and the recorded Herdr 1 peer.
use crate::{app::Smoke, mock_peer};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px, size};
use sheprd_client::protocol::ClientMessage;
use sheprd_commands::Command;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

const SELECTORS: [&str; 2] = ["shell-sidebar-drawer", "shell-sidebar-list"];

/// Runs the app's timer until the peer has answered everything.
fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &mpsc::Receiver<ClientMessage>) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut quiet = 0;
    while quiet < 20 {
        assert!(Instant::now() < deadline, "the peer never rests");
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
        let news = wire.try_iter().count() > 0;
        quiet = if news { 0 } else { quiet + 1 };
    }
}

/// The resizes sent since the last call.
fn resizes(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &mpsc::Receiver<ClientMessage>,
) -> usize {
    let mut sent = 0;
    for _ in 0..20 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
        let resize =
            |message: &ClientMessage| matches!(message, ClientMessage::ClientShellResize { .. });
        sent += wire.try_iter().filter(resize).count();
    }
    sent
}

fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"))
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let at = drawn(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

/// herdr-app #875: opening and closing the sidebar as a drawer leaves the
/// terminals where and as large as they are, on the host too, in a wide
/// window and in one too narrow to open it beside them.
#[gpui::test]
fn issue_875_the_sidebar_opens_over_the_terminals_without_a_resize(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("issue-875");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
        this.actions.board_hidden = true;
    });
    for width in [1376., 480.] {
        // Beside the terminals, today's way: the terminals give up room.
        view.update(cx, |this, _| {
            this.sidebar_look.opens_over = false;
            this.actions.board_hidden = true;
        });
        cx.simulate_resize(size(px(width), px(1032.)));
        settle(&view, cx, &wire);
        let rail = drawn(cx, "shell-terminal");
        if width > 1000. {
            press(cx, "rail-expand");
            assert!(drawn(cx, "shell-terminal").size.width < rail.size.width);
            press(cx, "shell-sidebar-toggle");
        }
        view.update(cx, |this, cx| {
            this.sidebar_look.opens_over = true;
            // Also for one who has the full sidebar open, as by default.
            this.actions.board_hidden = false;
            cx.notify();
        });
        settle(&view, cx, &wire);
        assert_eq!(drawn(cx, "shell-terminal"), rail, "{width}: closed");

        press(cx, "rail-expand");
        let [drawer, _] = SELECTORS.map(|selector| drawn(cx, selector));
        assert_eq!(drawer.size.width, px(300.), "{width}");
        assert!(drawer.intersects(&rail), "{width}: over the terminal");
        assert_eq!(drawn(cx, "shell-terminal"), rail, "{width}: open");
        press(cx, "shell-sidebar-toggle");
        for selector in SELECTORS {
            assert!(cx.debug_bounds(selector).is_none(), "{width}: {selector}");
        }
        // Command-B opens it too; a tap beside it closes it and types nothing.
        view.update(cx, |this, cx| {
            assert!(this.run_action(Command::ToggleSidebar).is_ok());
            cx.notify();
        });
        cx.run_until_parked();
        let open = drawn(cx, SELECTORS[0]);
        let beside = point(open.right() + px(40.), open.center().y);
        cx.simulate_click(beside, Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds(SELECTORS[0]).is_none(), "{width}: beside");
        view.read_with(cx, |this, _| {
            assert!(this.handoff.selection.is_none(), "{width}: the tap went on");
            assert!(!this.actions.board_hidden, "{width}: the choice is kept");
        });
        assert_eq!(resizes(&view, cx, &wire), 0, "{width}: the host resized");
    }
}

/// A row that goes to another space closes the drawer over it; a row that
/// only folds a host does not. A sheet takes its place.
#[gpui::test]
fn issue_875_going_somewhere_closes_the_drawer(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, wire) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("issue-875-rows");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
        this.sidebar_look.opens_over = true;
    });
    cx.simulate_resize(size(px(1376.), px(1032.)));
    settle(&view, cx, &wire);
    press(cx, "rail-expand");
    press(cx, "sidebar-agent-issue-875-rows-w2:p2");
    assert!(cx.debug_bounds(SELECTORS[0]).is_none(), "gone to the agent");
    settle(&view, cx, &wire);
    press(cx, "rail-expand");
    for _ in 0..2 {
        press(cx, "sidebar-chevron-issue-875-rows");
        drawn(cx, SELECTORS[0]);
    }
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.end_settings_modal(window, cx));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds(SELECTORS[0]).is_none(), "after a sheet");
}

/// With the sidebar on the right the drawer opens there, over the rail.
#[gpui::test]
fn issue_875_the_drawer_opens_on_the_sidebars_side(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host("issue-875-right");
        this.terminal.open = true;
        this.sidebar_look.opens_over = true;
        this.look.sidebar_side = crate::layout::SidebarSide::Right;
    });
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.run_until_parked();
    let rail = drawn(cx, "rail-expand");
    press(cx, "rail-expand");
    let drawer = drawn(cx, SELECTORS[0]);
    assert_eq!((drawer.right(), drawer.size.width), (px(1376.), px(300.)));
    assert!(drawer.contains(&rail.center()));
}
