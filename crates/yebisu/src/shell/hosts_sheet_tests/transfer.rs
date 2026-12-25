use super::*;
use crate::{hosts::SavedHosts, shell::add_host::AddHostStep};
use gpui::{ClipboardItem, Modifiers, px, size};

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

#[track_caller]
fn tap(cx: &mut VisualTestContext, id: &'static str) {
    draw(cx);
    let bounds = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(bounds.center(), Modifiers::default());
}

fn hosts_sheet(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = window(cx);
    cx.simulate_resize(size(px(1024.), px(768.)));
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        this.open_hosts(cx);
    });
    (view, cx)
}

#[gpui::test]
fn review_10988304163_the_list_goes_over_the_clipboard_and_opens_at_the_key_check(
    cx: &mut TestAppContext,
) {
    let (view, cx) = hosts_sheet(cx);
    draw(cx);
    assert!(
        cx.debug_bounds("hosts-copy-list").is_none(),
        "nothing to copy"
    );
    let saved = SavedHosts {
        targets: vec![HOST.into()],
        selected: HOST.into(),
        names: [(HOST.to_owned(), "pro-dev".to_owned())].into(),
        ..Default::default()
    };
    view.update(cx, |this, cx| {
        this.apply_setup_result(Ok(Reply::Hosts(saved.clone(), String::new())));
        cx.notify();
    });
    tap(cx, "hosts-copy-list");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, Some(crate::hosts::transfer::export(&saved)));
    // On the other iPad.
    cx.write_to_clipboard(ClipboardItem::new_string("list".into()));
    tap(cx, "hosts-paste-list");
    view.update(cx, |this, cx| {
        assert_eq!(this.setup.started, ["import list"]);
        this.setup.busy = false;
        let added = "Added 1 host.".to_owned();
        let mut after = saved.clone();
        after.targets.push("new@other.invalid".into());
        this.apply_setup_result(Ok(Reply::Imported(after, added.clone())));
        assert_eq!(this.setup.hosts, [HOST, "new@other.invalid"]);
        assert_eq!(this.setup.status, added);
        cx.notify();
    });
    // Open finds no trusted key: the way on is the fingerprint, not Retry.
    draw(cx);
    assert!(cx.debug_bounds("host-open-0").is_some());
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Open, HOST, cx);
        // The host test's own reply to the job is dropped.
        this.setup.epoch += 1;
        this.apply_setup_result(Err(crate::Error::UntrustedHost));
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("host-auth").is_none(), "Retry cannot help");
    tap(cx, "host-check-key");
    view.read_with(cx, |this, _| {
        let session = this.shell.hosts_sheet.add.as_ref();
        let session = session.unwrap_or_else(|| panic!("no sheet"));
        assert_eq!(
            (session.mode, session.flow.step),
            (SheetMode::Edit, AddHostStep::Address)
        );
        assert_eq!(session.flow.typed_host, HOST);
        assert!(session.flow.can_scan() && !session.flow.can_trust());
        assert!(!session.can_sign_in());
    });
}

#[gpui::test]
fn review_10988304163_another_failure_keeps_retry(cx: &mut TestAppContext) {
    let (view, cx) = hosts_sheet(cx);
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.hosts_open_add(SheetMode::Open, HOST, cx);
        this.setup.epoch += 1;
        this.apply_setup_result(Err(crate::Error::Ssh("the host is unreachable".into())));
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("host-auth").is_some());
    assert!(cx.debug_bounds("host-check-key").is_none());
}
