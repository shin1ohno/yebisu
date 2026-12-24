#![cfg(any())] // PORTING: not adapted to the input port yet
//! A window that was closed and opened again (`app.rs`, `open_main_window`):
//! the closed window's view is gone with its connection, and the new window's
//! view has the focus and its menus. GPUI's test platform has no reopen
//! callback, so the test opens both windows itself;
//! `scripts/ios/reopen-check.py` drives the callback in the Simulator.
use super::Smoke;
use crate::core_mock::{Host, paste::Probe};
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const HOST: &str = "private-core";

#[track_caller]
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Opens a window whose view follows the app's lifecycle, as the app does,
/// and connects it to `host`.
fn open_connected(cx: &mut TestAppContext, host: &Host, probe: &Probe) -> WindowHandle<Smoke> {
    let (backend, _) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    let window = cx.add_window(|window, cx| {
        let mut view = Smoke::new(cx);
        view.follow_lifecycle(cx);
        view.focus.clone().focus(window, cx);
        view
    });
    let opened = window.update(cx, |this, window, cx| {
        window.activate_window();
        this.select_host(HOST);
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(HOST.into(), "default".into(), None, cx)
    });
    assert!(matches!(opened, Ok(Ok(()))), "connect");
    wait("the view did not connect", || {
        window
            .update(cx, |this, _, cx| {
                this.poll_terminal(cx);
                this.terminal.live.connected && this.terminal.live.surface.is_some()
            })
            .unwrap_or_else(|e| panic!("window: {e}"))
    });
    cx.run_until_parked();
    window
}

#[track_caller]
fn assert_focus_and_menus(cx: &mut TestAppContext, window: WindowHandle<Smoke>) {
    let focused = window.update(cx, |this, window, _| this.terminal_has_keys());
    assert!(matches!(focused, Ok(true)), "its terminal has the focus");
    let menus = cx.update(|cx| cx.get_menus()).unwrap_or_default();
    let names = menus.iter().map(|menu| &*menu.name).collect::<Vec<_>>();
    assert!(names.starts_with(&["Terminal", "Edit"]), "menus: {names:?}");
}

#[gpui::test]
fn a_closed_windows_view_is_gone_and_a_new_one_takes_its_place(cx: &mut TestAppContext) {
    let host = Host::default();
    let (first, second) = (Probe::default(), Probe::default());

    let window = open_connected(cx, &host, &first);
    assert_focus_and_menus(cx, window);
    let closed = window
        .root(cx)
        .unwrap_or_else(|e| panic!("root: {e}"))
        .downgrade();
    assert!(closed.upgrade().is_some(), "alive while its window is open");
    assert!(!first.eof.load(Ordering::Acquire));

    // A closing window resigns first. GPUI's test platform would otherwise keep
    // it, and with it the view as its text input, as the active window.
    VisualTestContext::from_window(*window, cx).deactivate_window();
    window
        .update(cx, |_, window, _| window.remove_window())
        .unwrap_or_else(|e| panic!("close: {e}"));
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    // Nothing is left that could dial a host or answer a lifecycle phase.
    assert!(closed.upgrade().is_none(), "the closed view is still held");
    wait("the closed view's connection stayed open", || {
        first.eof.load(Ordering::Acquire)
    });

    // The menu bar outlives the window; the new view must fill it by itself.
    cx.update(|cx| cx.set_menus([]));
    let window = open_connected(cx, &host, &second);
    assert_focus_and_menus(cx, window);
    assert!(closed.upgrade().is_none());
    assert!(!second.eof.load(Ordering::Acquire), "the new view's link");
}
