//! The demo beside real hosts: what was open stays as it was.
use super::*;
use crate::shell::{
    host_menus::{HostMenuItem, MenuItemId, MenuScope},
    search::tests::connect,
    sidebar::long_press::PressedRow,
};

const STUDIO: &str = "me@studio.example";

fn start(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update_in(cx, |this, window, cx| this.start_demo(window, cx));
    wait(view, cx, "the demo did not open", connected);
}

#[gpui::test]
fn leaving_returns_to_the_shown_host_when_two_are_open(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["B", "A"]);
    let _b = connect(&view, cx, "B");
    let _a = connect(&view, cx, "A");
    start(&view, cx);
    view.update_in(cx, |this, window, cx| this.leave_demo(window, cx));
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, "A");
        assert!(this.terminal.live.connected);
    });
}

#[gpui::test]
fn the_launch_record_keeps_the_host_shown_before_the_demo(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["B", "A"]);
    let _b = connect(&view, cx, "B");
    let _a = connect(&view, cx, "A");
    let before = view.read_with(cx, |this, _| this.launch_snapshot());
    assert_eq!(before.selected.as_ref().map(|e| e.host.as_str()), Some("A"));
    start(&view, cx);
    let shown = view.read_with(cx, |this, _| this.launch_snapshot());
    assert_eq!(shown, before);
    // A host deleted meanwhile is not recorded.
    view.update(cx, |this, _| this.setup.hosts = vec!["B".into()]);
    let shown = view.read_with(cx, |this, _| this.launch_snapshot());
    assert_eq!(shown.selected, None);
}

#[gpui::test]
fn the_demo_is_picked_for_a_new_space_while_another_host_is_probed(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[STUDIO]);
    start(&view, cx);
    view.update(cx, |this, cx| this.open_new_space(cx));
    cx.run_until_parked();
    tap(cx, "new-space-host-0");
    view.update(cx, |this, cx| {
        this.new_space_probe_started();
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, "new-space-host-1");
    tap(cx, "new-space-create-0");
    wait(&view, cx, "the new space did not open", |this| {
        text(this).contains("Type help")
    });
}

#[gpui::test]
fn reconnect_in_the_demo_dials_no_real_host(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[STUDIO]);
    start(&view, cx);
    view.update(cx, |this, cx| {
        this.detach_core();
        this.connect_terminal(cx);
        assert!(this.board.hidden.is_empty());
    });
    wait(&view, cx, "the demo did not come back", connected);
}

#[gpui::test]
fn a_hidden_demo_is_dialed_again_without_ssh(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["A"]);
    start(&view, cx);
    let _a = connect(&view, cx, "A");
    view.update(cx, |this, cx| {
        this.resume_hidden_core(HOST.into(), "default".into(), cx);
        assert!(!this.board.hidden_core[HOST].live.connected);
    });
    wait(&view, cx, "the hidden demo did not come back", |this| {
        this.board.hidden_core[HOST].live.connected
    });
}

#[gpui::test]
fn opening_the_running_demo_keeps_its_connection(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["A"]);
    start(&view, cx);
    let link = view.read_with(cx, |this, _| this.terminal.link.generation);
    let _a = connect(&view, cx, "A");
    start(&view, cx);
    let now = view.read_with(cx, |this, _| this.terminal.link.generation);
    assert_eq!(now, link);
}

#[gpui::test]
fn the_demo_waits_for_a_running_host_job(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    view.update_in(cx, |this, window, cx| {
        this.setup.busy = true;
        this.start_demo(window, cx);
        assert!(!this.shell.demo.running() && this.shell.hosts_sheet.visible());
    });
}

#[gpui::test]
fn a_stale_leave_demo_does_not_close_an_open_sheet(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[STUDIO]);
    start(&view, cx);
    view.update_in(cx, |this, window, cx| {
        this.open_hosts(cx);
        let shown = MenuScope {
            host: HOST.into(),
            space: None,
        };
        let leave = MenuItemId::Host(HostMenuItem::LeaveDemo);
        assert!(this.run_menu_item(leave, &shown, window, cx).is_err());
        assert!(this.shell.hosts_sheet.visible() && this.shell.demo.running());
    });
}

#[gpui::test]
fn background_and_back_keeps_the_demo(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "input was not ready", typeable);
    answer(&view, cx);
    view.update(cx, |this, cx| {
        this.lifecycle(gpui::AppLifecyclePhase::Disconnected, cx);
        assert!(this.terminal.core.is_none());
        this.lifecycle(gpui::AppLifecyclePhase::Active, cx);
    });
    wait(&view, cx, "the demo did not come back", connected);
    assert_ne!(state(&view, cx, "t1"), Some(AgentState::Blocked));
}

#[gpui::test]
fn the_rails_host_menu_leaves_the_demo(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "the demo did not open", connected);
    view.update(cx, |this, cx| {
        this.actions.board_hidden = true;
        cx.notify();
    });
    cx.run_until_parked();
    let at = middle(cx, "rail-item-1");
    cx.simulate_event(gpui::LongPressEvent {
        start_position: at,
        position: at,
        phase: TouchPhase::Started,
    });
    cx.run_until_parked();
    tap(cx, "rail-menu-leave-demo");
    view.read_with(cx, |this, _| assert!(!this.shell.demo.running()));
}

/// Settings › Theme offers the colours of the connected host. The demo is no
/// host: the row says so, and nothing is dialled or left waiting.
#[gpui::test]
fn the_demo_says_why_it_has_no_ghostty_colours(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    start(&view, cx);
    let root = std::env::temp_dir().join(format!("yebisu-demo-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let host = crate::settings::SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = Some(host);
            this.begin_settings_modal(window, cx);
            this.settings_page = crate::settings_pages::Page::Appearance;
            cx.notify();
        });
    });
    cx.run_until_parked();
    let before = view.read_with(cx, |this, _| this.theme_key());
    tap(cx, "ghostty-read");
    let deadline = Instant::now() + Duration::from_secs(10);
    // The answer comes from a worker; the app polls the page for it.
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.ghostty_import.failure(HOST).is_some()
    }) {
        assert!(Instant::now() < deadline, "the demo gave no answer");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        let said = this.ghostty_import.failure(HOST).unwrap_or_default();
        assert!(said.contains("runs inside this app"), "{said}");
        assert_eq!(this.theme_key(), before);
    });
    assert!(cx.debug_bounds("ghostty-note").is_some(), "said in the row");
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn leaving_with_nothing_shown_before_opens_no_host(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["B"]);
    // As launch_restore/auto_connect.rs leaves it: hidden, not the user's.
    view.update(cx, |this, _| {
        let view = this.board.hidden_core.entry("B".into()).or_default();
        view.core_mode = true;
        view.auto_connected = true;
        view.reconnect.target = "B".into();
        view.reconnect.core_session_on_return = Some("default".into());
        assert!(!this.terminal.open);
    });
    let before = view.read_with(cx, |this, _| this.launch_snapshot());
    view.update_in(cx, |this, window, cx| this.start_demo(window, cx));
    wait(&view, cx, "the demo did not open", connected);
    view.update_in(cx, |this, window, cx| this.leave_demo(window, cx));
    view.read_with(cx, |this, _| {
        assert_eq!(this.launch_snapshot(), before);
        assert!(!this.terminal.open, "{}", this.terminal.reconnect.target);
    });
}

#[gpui::test]
fn the_sidebar_moves_what_leaving_returns_to(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["B", "A"]);
    let _b = connect(&view, cx, "B");
    let _a = connect(&view, cx, "A");
    start(&view, cx);
    for (host, leaves) in [("B", 1), ("A", 2)] {
        view.update(cx, |this, _| this.select_host(host));
        wait(&view, cx, "the host is not shown", |this| {
            this.terminal.reconnect.target == host
        });
        view.update(cx, |this, _| this.select_host(HOST));
        wait(&view, cx, "the demo is not shown", connected);
        for _ in 0..leaves {
            view.update_in(cx, |this, window, cx| this.leave_demo(window, cx));
        }
        view.read_with(cx, |this, _| {
            assert_eq!(this.terminal.reconnect.target, host)
        });
        start(&view, cx);
    }
}

/// Typed into Add host, the demo's address asks no name server and no host,
/// nor does the Hosts list.
#[test]
fn a_scan_of_the_demo_reaches_no_network() {
    let saved = crate::hosts::SavedHosts {
        targets: vec![HOST.into()],
        selected: HOST.into(),
        ..Default::default()
    };
    let pending = crate::setup::Pending::Saved;
    let refused = crate::setup::scan(&saved, HOST.into(), &pending, |_| {
        panic!("the network was tried")
    });
    assert!(refused.is_err_and(|error| error.to_string().contains("no network")));
}

/// Nothing of the demo is saved, a hidden space neither.
#[gpui::test]
fn a_space_of_the_demo_is_not_hidden(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "the demo did not open", connected);
    view.update(cx, |this, _| {
        let spaces = this.rail_hosts().into_iter().flat_map(|host| host.spaces);
        let ids: Vec<_> = spaces.map(|space| space.workspace_id).collect();
        assert!(!ids.is_empty());
        this.detach_core();
        for id in ids {
            let row = PressedRow::Space {
                host: HOST.into(),
                id,
                name: String::new(),
            };
            assert!(this.hidden_space_entries(&row).is_none());
        }
    });
}
