use super::*;
use crate::{
    Error,
    setup::Reply,
    shell::add_host::{Probe, SheetMode},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, size};

const HOST: &str = "me@box";

/// The sheet after a sign-in to [`HOST`] that ended with `reply`.
fn signed_in(
    cx: &mut TestAppContext,
    reply: crate::Result<Reply>,
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1600.)));
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.shell.hosts_sheet.auto_opened = true;
        this.hosts_open_add(SheetMode::Open, HOST, cx);
        // The job's own answer in a host test is dropped with its epoch.
        this.setup.epoch = this.setup.epoch.wrapping_add(1);
        this.apply_setup_result(reply);
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn issue_1505_a_host_without_herdr_gets_guidance_that_runs_nothing(cx: &mut TestAppContext) {
    let saved = crate::hosts::SavedHosts {
        targets: vec![HOST.into()],
        selected: HOST.into(),
        ..Default::default()
    };
    let reply = Reply::SignedIn(saved, String::new(), Probe::default());
    let (view, cx) = signed_in(cx, Ok(reply));
    let said = lines(HOST).join("\n");
    for word in [
        HOST,
        "herdr-core",
        "~/.local/bin",
        COMMAND,
        "installs nothing",
    ] {
        assert!(said.contains(word), "{word}: {said}");
    }
    let guide = cx
        .debug_bounds("host-install-guide")
        .unwrap_or_else(|| panic!("no guidance"));
    let started = view.read_with(cx, |this, _| this.setup.started.clone());
    cx.simulate_click(guide.center(), Modifiers::default());
    cx.run_until_parked();
    view.read_with(cx, |this, _| assert_eq!(this.setup.started, started));
}

#[gpui::test]
fn issue_1505_a_refusal_or_an_old_herdr_gets_no_guidance(cx: &mut TestAppContext) {
    let (_, cx) = signed_in(cx, Err(Error::Ssh("Permission denied".into())));
    assert!(cx.debug_bounds("notice-sign-in").is_some());
    assert!(cx.debug_bounds("host-install-guide").is_none());
    for notice in [
        Notice::HerdrOutdated,
        Notice::HerdrSilent,
        Notice::ScanFailed("x".into()),
        Notice::Mismatch {
            expected: "a".into(),
            seen: "b".into(),
        },
    ] {
        assert!(!guided(Some(&notice)), "{notice:?}");
    }
}
