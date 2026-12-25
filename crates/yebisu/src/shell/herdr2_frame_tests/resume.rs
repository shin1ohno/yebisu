//! The … menu offers to resume an agent that ended with its host.
use crate::shell::sidebar::tests::agent_menu::{end_herdr2, herdr2};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use sheprd_core_client::wire::Terminal;
use std::time::Duration;

fn list(address: &str, pid: i32, argv: &[&str]) -> Vec<Terminal> {
    let value = serde_json::json!([{"address": address, "state": "live", "pid": pid,
        "cwd": "/w", "foreground": {"pid": pid + 1, "name": argv[0], "argv": argv}}]);
    serde_json::from_value(value).unwrap_or_else(|e| panic!("wire: {e}"))
}

#[gpui::test]
fn issue_429_the_menu_types_the_resume_command_without_return(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "resume");
    let open = |cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.shell.frame.overflow_open = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.debug_bounds("shell-overflow-item-Type resume command")
    };
    assert!(open(cx).is_none(), "nothing to resume");
    let agent = ["claude", "--resume", "0b7c1f2e"];
    view.read_with(cx, |this, _| {
        let focused = crate::board::snapshot(&this.terminal.live);
        let focused = focused.and_then(|s| s.focused_pane_id.clone());
        let focused = focused.unwrap_or_else(|| panic!("a pane"));
        let core = this.terminal.core.as_ref();
        let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
        let _ = mailbox.note_now(&list(&focused, 100, &agent));
        let _ = mailbox.note_now(&list(&focused, 200, &["-zsh"]));
    });
    let row = open(cx).unwrap_or_else(|| panic!("the row"));
    while receipts.try_recv().is_ok() {}
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    let (_, typed) = receipts
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|e| panic!("nothing was typed: {e}"));
    let typed = String::from_utf8_lossy(&typed).into_owned();
    assert!(typed.contains("claude --resume 0b7c1f2e"), "{typed:?}");
    assert!(!typed.contains(['\r', '\n']), "{typed:?}");
    assert!(receipts.recv_timeout(Duration::from_millis(100)).is_err());
    end_herdr2(&view, cx, &root);
}
