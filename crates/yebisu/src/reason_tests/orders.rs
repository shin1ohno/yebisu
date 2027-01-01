//! How long a reason lasts on a host of Herdr 2 that does not fit (docs/terminal.md,
//! "The status line").
use super::{
    drawn,
    hosts::{MARK, PANEL, options, tap, tap_terminal, window},
    shows,
};
use crate::{
    app::Smoke,
    shell::HerdrKind,
    terminal_links::tests::changes_scene::{install, ready, settle, wait},
};
use gpui::{AppLifecyclePhase, TestAppContext};

/// Shows host b, whose core speaks a generation of its own.
fn dial_incompatible(this: &mut Smoke) {
    this.select_host_kind("b", HerdrKind::Herdr2);
    let generation = this.terminal.link.reset_for_core();
    let core = crate::core::Session::start(
        "b".into(),
        generation,
        this.terminal.link.inbox.clone(),
        || {
            let newer = sheprd_core_client::hello::Mismatch::Newer(77);
            Err(sheprd_core_client::Error::Compat(newer).into())
        },
        None,
        crate::shell::single_pane::Mailbox::detached(),
    );
    this.terminal.core = Some(core.unwrap_or_else(|e| panic!("start: {e}")));
    this.terminal.open = true;
}

/// dc-r5r6/r5-4.4 on Herdr 2, where the link has no stop reason of its own:
/// each paint asks the ended core for the terminal's size, and what comes of
/// that must not stand in for the version.
#[gpui::test]
fn a_herdr2_version_that_does_not_fit_stays_the_reason(cx: &mut TestAppContext) {
    const ITEM: &str = "dc-r5r6/r5-4.4 Herdr 2";
    let (view, cx) = window(cx);
    let _a = install(&view, cx, "a", options());
    view.update(cx, |this, cx| {
        dial_incompatible(this);
        cx.notify();
    });
    wait(&view, cx, "the dial did not end", |this| {
        this.terminal.mismatch().is_some() && this.terminal.reason().is_some()
    });
    settle(&view, cx);
    let exact = view.read_with(cx, |this, _| this.terminal_status());
    assert!(exact.starts_with("Version mismatch: "), "{ITEM}: {exact}");
    assert!(exact.contains("generation 77"), "{ITEM}: {exact}");
    assert_eq!(drawn(&view, cx, &exact), Ok(()), "{ITEM}: after the dial");

    // Read. The mark keeps it, and the way back to the front says it again.
    tap_terminal(&view, cx);
    settle(&view, cx);
    assert!(cx.debug_bounds(PANEL).is_none(), "{ITEM}: after a tap");
    assert!(cx.debug_bounds(MARK).is_some(), "{ITEM}: no mark");
    let kept = view.read_with(cx, |this, _| this.terminal_status());
    assert_eq!(kept, exact, "{ITEM}: behind the mark");
    for phase in [AppLifecyclePhase::Inactive, AppLifecyclePhase::Active] {
        view.update(cx, |this, cx| this.lifecycle(phase, cx));
    }
    assert_eq!(drawn(&view, cx, &exact), Ok(()), "{ITEM}: on the return");

    tap(cx, "sidebar-space-a-w1");
    wait(&view, cx, "host a is not shown", |this| {
        this.terminal.reconnect.target == "a" && ready(this)
    });
    assert!(cx.debug_bounds(PANEL).is_none(), "{ITEM}: on host a");
    let short = shows(cx, "sidebar-host-b-SSH · Herdr 2 · Version mismatch");
    assert!(short, "{ITEM}: the row of host b says something else");
    view.update(cx, |this, cx| {
        this.select_host("b");
        cx.notify();
    });
    assert_eq!(drawn(&view, cx, &exact), Ok(()), "{ITEM}: shown again");
}
