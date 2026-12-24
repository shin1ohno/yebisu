//! The demo as a person meets it: raw touches on the drawn window, the real
//! Herdr 2 worker, and the herd's own state as the receipt.
use super::*;
use crate::shell::search::tests::type_text;
use gpui::{
    Entity, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, size,
};
use std::time::{Duration, Instant};
use yebisu_parity::demo::{AgentState, DemoHerd, HOST};

const HOST_ROW: &str = "sidebar-host-demo@demo.invalid";

/// The app after its saved hosts loaded, drawn `width` points wide.
fn launched<'a>(
    cx: &'a mut TestAppContext,
    width: f32,
    hosts: &[&str],
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1000.)));
    cx.update(|window, _| window.activate_window());
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.setup.busy = false;
        this.setup.hosts = hosts.iter().map(|host| (*host).to_owned()).collect();
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = middle(cx, selector);
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

fn middle(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
        .center()
}

/// A long press of a finger: GPUI's own delay is 500 ms.
fn hold(cx: &mut VisualTestContext, selector: &'static str) {
    let at = middle(cx, selector);
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
    touch(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
}

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let done = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
            ready(this)
        });
        cx.run_until_parked();
        if done {
            return;
        }
        if Instant::now() >= deadline {
            let status = view.read_with(cx, |this, _| this.terminal.live.status.clone());
            panic!("{what}: {status}: {}", screen(view, cx));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn text(this: &Smoke) -> String {
    let surface = this.terminal.live.surface.as_ref();
    surface.map_or_else(String::new, |surface| {
        let cells = surface.frame.cells.iter();
        cells.map(|cell| cell.symbol.as_str()).collect()
    })
}

fn screen(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| text(this))
}

fn connected(this: &Smoke) -> bool {
    this.terminal.reconnect.target == HOST
        && this.terminal.live.connected
        && this.terminal.live.surface.is_some()
}

/// The first agent is drawn at the window's size, so a key reaches it.
fn typeable(this: &Smoke) -> bool {
    let sized = this.terminal.size.is_some() && this.terminal.input.ready;
    connected(this) && sized && text(this).contains("cargo test -p checkout")
}

/// Answers the first agent and waits until the herd has it.
fn answer(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    type_text(view, cx, "1");
    let deadline = Instant::now() + Duration::from_secs(5);
    while state(view, cx, "t1") == Some(AgentState::Blocked) {
        assert!(Instant::now() < deadline, "the answer did not arrive");
        wait(view, cx, "the demo was lost", connected);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Reads the herd, the peer behind the socket.
fn herd<T>(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&DemoHerd) -> T,
) -> T {
    view.read_with(cx, |this, _| {
        let herd = this.shell.demo.herd.as_ref();
        let herd = herd.unwrap_or_else(|| panic!("no demo runs"));
        read(&herd.demo.lock().unwrap_or_else(|e| e.into_inner()))
    })
}

fn state(view: &Entity<Smoke>, cx: &mut VisualTestContext, address: &str) -> Option<AgentState> {
    herd(view, cx, |herd| {
        let record = herd.terminal(address).ok()?;
        record.status.as_ref().map(|status| status.state)
    })
}

fn spaces(this: &mut Smoke) -> Vec<String> {
    let rows = this.sidebar_rows("").rows;
    rows.into_iter()
        .filter_map(|row| match row {
            crate::shell::sidebar_list::ListRow::Space(space) => Some(space.entry.name),
            _ => None,
        })
        .collect()
}

/// One tap from the first launch opens the demo, and its agent answers.
fn first_launch(cx: &mut TestAppContext, width: f32) {
    let (view, cx) = launched(cx, width, &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "the demo did not open", connected);
    wait(&view, cx, "the first agent's question", |this| {
        text(this).contains("cargo test -p checkout")
    });
    view.update(cx, |this, _| {
        assert!(!this.shell.hosts_sheet.visible());
        assert!(this.setup.hosts.is_empty(), "the demo was saved");
        assert_eq!(this.launch_snapshot().selected, None);
        assert!(this.launch_snapshot().others.is_empty());
        assert_eq!(
            spaces(this),
            ["studio · shop", "studio · site", "lab · sensors"]
        );
    });
    let agents = |this: &mut Smoke| this.sidebar_rows("").agents.len();
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.update(cx, |this, _| agents(this)) < 7 {
        assert!(Instant::now() < deadline, "the agents are not listed");
        wait(&view, cx, "the demo was lost", connected);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui::test]
fn one_tap_at_the_first_launch_opens_the_demo(cx: &mut TestAppContext) {
    first_launch(cx, 1200.);
}

#[gpui::test]
fn one_tap_opens_the_demo_in_a_narrow_window(cx: &mut TestAppContext) {
    first_launch(cx, 390.);
}

#[gpui::test]
fn the_first_run_sidebar_offers_the_demo_too(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    view.update(cx, |this, cx| this.hosts_close(cx));
    cx.run_until_parked();
    tap(cx, "first-run-demo");
    wait(&view, cx, "the demo did not open", connected);
}

#[gpui::test]
fn an_answer_typed_in_the_demo_reaches_its_agent_once(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "input was not ready", typeable);
    assert_eq!(state(&view, cx, "t1"), Some(AgentState::Blocked));
    let neighbour = |view: &_, cx: &mut _| {
        herd(view, cx, |herd| {
            let screen = herd.screen("t2").unwrap_or_else(|e| panic!("{e}"));
            screen.lines.len()
        })
    };
    let before = neighbour(&view, cx);
    answer(&view, cx);
    // The agent goes on by itself: the herd's clock runs without input.
    wait(&view, cx, "the agent did not go on", |this| {
        !text(this).contains("Run cargo test -p checkout?")
    });
    assert_eq!(neighbour(&view, cx), before, "another terminal got input");
}

#[gpui::test]
fn the_demo_row_says_there_is_no_network(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "the demo did not open", connected);
    view.update(cx, |this, _| {
        let rows = this.sidebar_rows("").rows;
        let host = rows.iter().find_map(|row| match row {
            crate::shell::sidebar_list::ListRow::Host(host) => Some(host),
            _ => None,
        });
        let host = host.unwrap_or_else(|| panic!("no host row"));
        assert_eq!(host.name.display(), "Demo herd");
        assert_eq!(host.connection_detail(), "Demo · no network");
    });
}

#[gpui::test]
fn leave_demo_in_the_rows_menu_returns_to_add_host(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "the demo did not open", connected);
    hold(cx, HOST_ROW);
    tap(cx, "sidebar-long-press-host.leave_demo");
    view.update(cx, |this, _| {
        assert!(!this.shell.demo.running());
        assert!(!this.terminal.open);
        assert!(!this.host_connected(HOST));
        assert!(spaces(this).is_empty());
        assert!(this.shell.hosts_sheet.add.is_some(), "Add host is offered");
    });
    // And the demo can be tried again, fresh.
    tap(cx, "add-host-demo");
    wait(&view, cx, "the second demo did not open", connected);
    assert_eq!(state(&view, cx, "t1"), Some(AgentState::Blocked));
}

#[gpui::test]
fn the_demo_row_has_nothing_to_edit_or_forward(cx: &mut TestAppContext) {
    use crate::shell::host_menus::{HostMenuItem, MenuItemId};
    let (view, cx) = launched(cx, 1200., &["me@studio.example"]);
    view.update_in(cx, |this, window, cx| this.start_demo(window, cx));
    wait(&view, cx, "the demo did not open", connected);
    // Also while a real host is selected: Forward port works on any row.
    for select in [HOST, "me@studio.example"] {
        view.update_in(cx, |this, window, cx| {
            this.select_host(select);
            this.sidebar_long_press(
                crate::shell::sidebar::long_press::PressedRow::Host(HOST.into()),
                Point::default(),
            );
            let menu = this.shell.sidebar.long_press.clone();
            let menu = menu.unwrap_or_else(|| panic!("no menu"));
            for (item, enabled) in [
                (HostMenuItem::Edit, false),
                (HostMenuItem::ForwardPort, false),
                (HostMenuItem::LeaveDemo, true),
            ] {
                let item = MenuItemId::Host(item);
                let entry = menu.entries.iter().find(|entry| entry.item == item);
                assert_eq!(entry.map(|entry| entry.enabled), Some(enabled), "{item:?}");
                if !enabled {
                    assert!(this.run_menu_item(item, &menu.shown, window, cx).is_err());
                }
            }
            assert!(!this.forward_sheet_open());
            assert!(!this.shell.hosts_sheet.visible());
        });
    }
}

#[gpui::test]
fn leaving_the_demo_shows_the_host_that_was_open(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &["B", "A"]);
    let _receipts = crate::shell::search::tests::connect(&view, cx, "A");
    view.update_in(cx, |this, window, cx| this.start_demo(window, cx));
    wait(&view, cx, "the demo did not open", connected);
    view.update(cx, |this, cx| {
        let recorded = this.launch_snapshot().selected.map(|entry| entry.host);
        assert_eq!(recorded.as_deref(), Some("A"), "the demo is recorded");
        this.open_hosts(cx);
    });
    cx.run_until_parked();
    tap(cx, "host-leave-demo");
    view.update(cx, |this, _| {
        assert_eq!(this.terminal.reconnect.target, "A");
        assert!(this.terminal.open && this.terminal.live.connected);
        assert!(!this.board.hidden_core.contains_key(HOST));
        assert_eq!(this.setup.hosts, ["B", "A"]);
    });
}

#[gpui::test]
fn reconnect_shows_the_same_herd(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "input was not ready", typeable);
    answer(&view, cx);
    view.update(cx, |this, _| this.detach_core());
    view.update(cx, |this, cx| this.connect_terminal(cx));
    wait(&view, cx, "the demo did not come back", connected);
    assert_ne!(state(&view, cx, "t1"), Some(AgentState::Blocked));
}

#[gpui::test]
fn new_space_works_in_the_demo_without_a_probe(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    tap(cx, "add-host-demo");
    wait(&view, cx, "the demo did not open", connected);
    view.update(cx, |this, cx| this.open_new_space(cx));
    cx.run_until_parked();
    tap(cx, "new-space-host-0");
    let before = herd(&view, cx, |herd| herd.terminals().count());
    // Create is enabled at once: the demo's Herdr is known.
    tap(cx, "new-space-create-0");
    let deadline = Instant::now() + Duration::from_secs(10);
    while herd(&view, cx, |herd| herd.terminals().count()) == before {
        assert!(Instant::now() < deadline, "no terminal was started");
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    wait(&view, cx, "the new space is not listed", |this| {
        text(this).contains("Type help")
    });
    assert_eq!(view.update(cx, |this, _| spaces(this)).len(), 4);
}

#[gpui::test]
fn no_herdr1_connection_is_tried_for_the_demo(cx: &mut TestAppContext) {
    let (view, cx) = launched(cx, 1200., &[]);
    view.update(cx, |this, cx| {
        this.start_herdr1_connection(HOST.into(), cx);
        assert!(this.board.hidden.is_empty(), "an SSH dial was started");
    });
}

#[test]
fn a_command_over_ssh_is_refused_for_the_demo_before_the_client() {
    let refused = crate::core::remote::run_ssh_command(HOST, "true", Duration::ZERO, 1, || false);
    assert!(matches!(
        refused,
        Err(sheprd_client::Error::Ssh(
            sheprd_client::ssh::Error::InvalidTarget
        ))
    ));
}

/// Every command goes through `core::remote`, which refuses the demo's host,
/// and the demo itself carries no test switch or test peer.
#[test]
fn the_demo_has_no_way_to_the_network_or_to_qa_code() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![source.clone()];
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap_or_else(|e| panic!("{e}")) {
            let path = entry.unwrap_or_else(|e| panic!("{e}")).path();
            let name = path.to_string_lossy().into_owned();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if !name.ends_with(".rs") || name.contains("tests") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}"));
            read += 1;
            assert!(
                name.ends_with("core/remote.rs")
                    || !text.contains(concat!("sheprd_client::", "run_ssh_command")),
                "{name} runs a command past core::remote"
            );
            if name.contains("shell/demo") {
                for word in ["YEBISU_", "core_mock", "mock_peer", "Documents", "std::env"] {
                    assert!(!text.contains(word), "{word} in {name}");
                }
            }
        }
    }
    assert!(read > 100);
}

#[path = "demo_tests/hosts.rs"]
mod hosts;
