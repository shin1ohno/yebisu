use super::{host_state::HostState, *};
use gpui::{px, size};
use std::sync::{Arc, Mutex};

const UP: &str = "a@up.invalid";
const DOWN: &str = "b@down.invalid";

fn failed(text: &str) -> crate::Result<Reply> {
    Err(crate::Error::RouteFailed { text: text.into() })
}

/// The reply of the real scan path for a scan that ends in `found`.
fn scanned(host: &str, found: crate::setup::RoutedFound) -> crate::Result<Reply> {
    let saved = crate::hosts::SavedHosts {
        targets: vec![host.into()],
        selected: host.into(),
        ..Default::default()
    };
    let pending = crate::setup::Pending::Saved;
    crate::setup::scan(&saved, host.into(), &pending, |_| Ok(found))
}

/// Saved hosts `UP` and `DOWN`, and what was asked, in order.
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
            use crate::setup::RoutedFound;
            if let Ok(mut log) = log.lock() {
                log.push(host.to_owned());
            }
            let found = if host == UP {
                RoutedFound::Trusted { pinned: Vec::new() }
            } else {
                RoutedFound::Refused(sheprd_client::ssh::SshFailure::Unreachable)
            };
            host_state::state_of(&scanned(host, found))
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
    log.lock().map(|log| log.clone()).unwrap_or_default()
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
    use crate::setup::RoutedFound;
    let changed = RoutedFound::Changed {
        pinned: Vec::new(),
        offered: Vec::new(),
    };
    assert_eq!(
        host_state::state_of(&scanned(UP, changed)),
        Some(HostState::KeyChanged)
    );
    assert_eq!(
        host_state::state_of(&failed("could not reach the jump")),
        Some(HostState::NoAnswer)
    );
    // Not asked at all: the row says nothing.
    let storage = Err(std::io::Error::other("no file").into());
    assert_eq!(host_state::state_of(&storage), None);
}
