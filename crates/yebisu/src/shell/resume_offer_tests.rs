use crate::shell::shared_doc_rig::{Shared, block, redraw, tab};
use gpui::{Modifiers, TestAppContext};
use serde_json::{Value, json};

/// herdr-app #1568: one press types the command into that terminal once.
#[gpui::test]
fn issue_1568_continue_types_the_agents_command_once(cx: &mut TestAppContext) {
    let doc = json!({"spaces": [{"id": "sp1", "tabs": [
        tab("tb1", "row", vec![block("t1"), block("t2")]),
    ]}]});
    let (shared, cx) = Shared::open(cx, "resume", doc, &["t1", "t2"]);
    let list = |pid: i32, extra: Value| {
        let terminal = |address: &str| {
            let mut terminal = json!({"address": address, "state": "live", "argv": ["zsh"],
                "cwd": "/w/app", "pid": pid});
            if address == "t1"
                && let (Some(terminal), Some(extra)) = (terminal.as_object_mut(), extra.as_object())
            {
                terminal.extend(extra.clone());
            }
            terminal
        };
        json!([terminal("t1"), terminal("t2")])
    };
    let note = |cx: &mut gpui::VisualTestContext, list: Value| {
        shared.view.update(cx, |this, cx| {
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("core"));
            core.statuses_mailbox().note_list(list);
            cx.notify();
        });
        redraw(cx);
    };
    note(
        cx,
        list(1, json!({"status": {"app": "claude", "state": "idle"}})),
    );
    assert!(cx.debug_bounds("resume-offer").is_none(), "the agent runs");
    // The worker keeps it in the iPad's file for the next connection.
    shared.until(cx, "the file", |_| shared.saved().contains("claude"));
    note(cx, list(2, json!({"reason": "stopped_by_restart"})));
    shared.until(cx, "the pane takes input", |this| this.terminal.input.ready);
    assert!(
        cx.debug_bounds("resume-command").is_some(),
        "what Continue types is shown first"
    );
    let at = cx.debug_bounds("resume-continue");
    let at = at.unwrap_or_else(|| panic!("no Continue")).center();
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    let text = |this: &crate::app::Smoke| {
        let surface = this.terminal.live.surface.clone();
        let cells = surface.iter().flat_map(|surface| &surface.frame.cells);
        cells.map(|cell| cell.symbol.as_str()).collect::<String>()
    };
    // The mock echoes what a terminal reads.
    shared.until(cx, "the command", |this| {
        text(this).contains("claude --continue")
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    shared.until(cx, "the rest", |_| true);
    let shown = shared.view.read_with(cx, |this, _| text(this));
    assert_eq!(shown.matches("claude --continue").count(), 1);
    assert!(cx.debug_bounds("resume-offer").is_none());
}
