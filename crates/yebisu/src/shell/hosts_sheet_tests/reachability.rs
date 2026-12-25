use super::{host_state::HostState, *};
use crate::setup::{RoutedFound, ScanStop};
use gpui::{px, size};
use std::sync::{Arc, Mutex};

const UP: &str = "a@up.invalid";
const DOWN: &str = "b@down.invalid";

/// What the row says of a scan that ends in `found`.
fn scanned(host: &str, found: Result<RoutedFound, ScanStop>) -> Option<HostState> {
    let saved = crate::hosts::SavedHosts {
        targets: vec![host.into()],
        selected: host.into(),
        ..Default::default()
    };
    host_state::ask(&saved, host, |_| found)
}

/// Saved hosts `UP` and `DOWN`, and what was asked.
fn list(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    Arc<Mutex<Vec<String>>>,
    &mut VisualTestContext,
) {
    let (view, cx) = window(cx);
    cx.simulate_resize(size(px(1024.), px(768.)));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    view.update(cx, |this, _| {
        this.setup.hosts = vec![UP.into(), DOWN.into()];
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        this.shell.hosts_sheet.states.probe = Some(Arc::new(move |host| {
            if let Ok(mut log) = log.lock() {
                log.push(host.to_owned());
            }
            let found = if host == UP {
                RoutedFound::Trusted { pinned: Vec::new() }
            } else {
                RoutedFound::Refused(sheprd_client::ssh::SshFailure::Unreachable)
            };
            scanned(host, Ok(found))
        }));
    });
    (view, asked, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

fn asked(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    let mut asked = log.lock().map(|log| log.clone()).unwrap_or_default();
    // Asked at the same time, in no order.
    asked.sort();
    asked
}

#[gpui::test]
fn review_12581314086_the_hosts_list_says_which_hosts_answer(cx: &mut TestAppContext) {
    let (view, log, cx) = list(cx);
    view.update(cx, |this, cx| this.open_hosts(cx));
    // The first frame says that it is asking.
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("host-state-0-Checking…").is_some());
    draw(cx);
    let row = cx
        .debug_bounds("hosts-row-0")
        .unwrap_or_else(|| panic!("no row"));
    let up = cx
        .debug_bounds("host-state-0-Reachable")
        .unwrap_or_else(|| panic!("UP is not marked"));
    assert!(row.contains(&up.origin) && row.contains(&up.bottom_right()));
    assert!(cx.debug_bounds("host-state-1-No answer").is_some());
    assert_eq!(asked(&log), [UP, DOWN]);
    view.update(cx, |this, cx| {
        // Asked, not opened: no terminal, no job, nothing to trust.
        assert!(!this.terminal.open && this.setup.pending.is_none());
        assert!(this.setup.started.is_empty() && !this.setup.busy);
        // Again at once: the answers are still new.
        this.hosts_close(cx);
        this.open_hosts(cx);
    });
    draw(cx);
    assert_eq!(asked(&log).len(), 2);
    assert!(cx.debug_bounds("host-state-1-No answer").is_some());
}

#[gpui::test]
fn review_12581314086_a_list_that_opens_itself_asks_nobody_under_tap_reconnect(
    cx: &mut TestAppContext,
) {
    let (view, log, cx) = list(cx);
    let open = |automatic, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.terminal.reconnect.automatic = automatic;
            this.shell.hosts_sheet.close();
            this.shell.hosts_sheet.auto_opened = false;
            // An empty record: the launch is over at the next poll.
            this.launch = crate::launch_restore::LaunchRestore::loaded(Some(Default::default()));
            this.launch.running_probe = Some(Arc::new(|_| Ok(Default::default())));
            this.poll_terminal(cx);
            cx.notify();
        });
        draw(cx);
        assert!(view.read_with(cx, |this, _| this.shell.hosts_sheet.list_open));
    };
    open(false, cx);
    assert!(asked(&log).is_empty(), "asked without a tap");
    open(true, cx);
    assert_eq!(asked(&log), [UP, DOWN]);
}

#[test]
fn review_12581314086_a_changed_key_is_neither_up_nor_down() {
    let changed = RoutedFound::Changed {
        pinned: Vec::new(),
        offered: Vec::new(),
    };
    assert_eq!(scanned(UP, Ok(changed)), Some(HostState::KeyChanged));
    let jump = ScanStop::Jump {
        leg: 0,
        failure: herdr_ssh::JumpFailure::Session(herdr_ssh::Failure::Unreachable),
    };
    assert_eq!(scanned(UP, Err(jump)), Some(HostState::NoAnswer));
    // Not asked at all: the row says nothing.
    let storage = ScanStop::Other(std::io::Error::other("no file").into());
    assert_eq!(scanned(UP, Err(storage)), None);
}

/// Asking a host behind a jump signs in on the jump.
#[gpui::test]
fn review_12581314086_no_jump_sees_a_sign_in_nobody_asked_for(cx: &mut TestAppContext) {
    let (view, log, cx) = list(cx);
    let behind = "c@behind.invalid";
    view.update(cx, |this, cx| {
        let options = crate::hosts::ssh_options::SshOptions {
            jumps: vec![UP.into()],
            host_key_alias: None,
        };
        let saved = crate::hosts::SavedHosts {
            targets: vec![UP.into(), DOWN.into(), behind.into()],
            selected: UP.into(),
            ssh_options: [(behind.to_owned(), options)].into(),
            ..Default::default()
        };
        this.apply_setup_result(Ok(Reply::Hosts(saved, String::new())));
        this.open_hosts(cx);
    });
    draw(cx);
    assert_eq!(asked(&log), [UP, DOWN], "the jump was signed in on");
    view.update(cx, |this, cx| {
        assert_eq!(this.host_state(behind), None);
        // A connection there says that the key is welcome.
        this.terminal.reconnect.target = UP.into();
        this.terminal.live.connected = true;
        this.hosts_close(cx);
        this.open_hosts(cx);
    });
    draw(cx);
    assert_eq!(asked(&log), [UP, DOWN, behind]);
}

/// A dial that hangs outlives the list, so opening the list again and again
/// adds none; and nothing starts while the app is away.
#[gpui::test]
fn review_12581314086_at_most_four_hosts_are_asked_at_once(cx: &mut TestAppContext) {
    let (view, log, cx) = list(cx);
    view.update(cx, |this, _| {
        this.setup.hosts = (0..9).map(|n| format!("u@h{n}.invalid")).collect();
        this.launch.away = true;
    });
    let paint = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
    };
    let running = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.hosts_sheet.states.running())
    };
    view.update(cx, |this, cx| this.open_hosts(cx));
    paint(cx);
    assert_eq!(running(cx), 0, "asked while the app was away");
    view.update(cx, |this, _| this.launch.away = false);
    for _ in 0..3 {
        paint(cx);
        assert_eq!(running(cx), 4);
        view.update(cx, |this, cx| {
            this.hosts_close(cx);
            this.open_hosts(cx);
        });
    }
    draw(cx);
    assert_eq!(running(cx), 0);
    let all: Vec<_> = (0..9).map(|n| format!("u@h{n}.invalid")).collect();
    assert_eq!(asked(&log), all, "each once");
}
