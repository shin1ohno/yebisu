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

/// The menu was drawn at a prompt; the shell runs something at the tap, and
/// nothing is typed into that.
#[gpui::test]
fn a_tap_types_nothing_into_a_shell_that_got_busy(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "resume-busy");
    let note = |cx: &mut VisualTestContext, pid: i32, argv: &[&str]| {
        view.read_with(cx, |this, _| {
            let snapshot = crate::board::snapshot(&this.terminal.live);
            let focused = snapshot.and_then(|s| s.focused_pane_id.clone());
            let focused = focused.unwrap_or_else(|| panic!("a pane"));
            let core = this.terminal.core.as_ref();
            let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
            let _ = mailbox.note_now(&list(&focused, pid, argv));
        });
    };
    note(cx, 100, &["claude"]);
    note(cx, 200, &["-zsh"]);
    view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.run_until_parked();
    let row = cx
        .debug_bounds("shell-overflow-item-Type resume command")
        .unwrap_or_else(|| panic!("the row"));
    note(cx, 200, &["vim"]);
    while receipts.try_recv().is_ok() {}
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(receipts.recv_timeout(Duration::from_millis(300)).is_err());
    // A tap that was already on its way to an older connection is refused.
    let stale = view.read_with(cx, |this, _| {
        let generation = this.terminal.link.generation;
        crate::terminal_input::destination(&this.terminal.live, generation.wrapping_add(1))
    });
    note(cx, 200, &["-zsh"]);
    view.read_with(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("core"));
        let at = stale.unwrap_or_else(|| panic!("a destination"));
        let text = sheprd_client::protocol::ClientPaneInputEvent::Paste("late".into());
        core.send(crate::core::Command::Input(at, text))
            .unwrap_or_else(|e| panic!("send: {e}"));
    });
    assert!(receipts.recv_timeout(Duration::from_millis(300)).is_err());
    end_herdr2(&view, cx, &root);
}
