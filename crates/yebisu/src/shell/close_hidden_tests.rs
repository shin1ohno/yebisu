//! herdr-app #1251 with F25: a tab's close also ends the panes the tab hides,
//! so every way to close it asks, counts them and names them.
use super::tests::{bounds, draw, hold, list, tap};
use crate::{
    app::Smoke,
    core::Command as CoreCommand,
    shell::shared_doc_rig::{Shared, block, redraw, tab},
};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::json;
use sheprd_commands::Command;

/// A tab with a second pane, `t2`, and one that shows `t1` and hides `t9`.
fn hiding(cx: &mut TestAppContext) -> (Shared, &mut VisualTestContext) {
    let mut hidden = block("t9");
    hidden["hidden"] = json!(true);
    let doc = json!({"spaces": [{"id": "sp1", "name": "One", "tabs": [
        tab("a", "row", vec![block("t1"), hidden]),
        tab("b", "row", vec![block("t2")]),
    ]}]});
    let (shared, cx) = Shared::open(cx, "close-hidden", doc, &["t1", "t2", "t9"]);
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    shared.until(cx, "t1 alone", |this| {
        let tabs = this.core_tabs();
        tabs.len() == 2 && tabs[0].active && tabs[0].panes == ["t1"]
    });
    // Idle shells close at once here, so only the hidden program asks.
    shared
        .view
        .update(cx, |this, _| this.shell.close.shells_at_once = true);
    (shared, cx)
}

fn running(shared: &Shared) -> Vec<String> {
    let (probe, _) = shared
        .host
        .recorded(false)
        .unwrap_or_else(|e| panic!("probe: {e}"));
    let list = probe.core().list(false);
    let list = list.unwrap_or_else(|e| panic!("list: {e}")).terminals;
    list.into_iter().map(|info| info.address).collect()
}

fn question(shared: &Shared, cx: &mut VisualTestContext) -> Option<String> {
    shared.view.read_with(cx, |this, _| {
        let ask = this.shell.close.ask.as_ref();
        ask.map(|ask| format!("{} {}", ask.title, ask.detail))
    })
}

/// What a way to close does to the drawn window.
type Way = fn(&Shared, &mut VisualTestContext);

fn send(shared: &Shared, cx: &mut VisualTestContext, act: impl FnOnce(&mut Smoke)) {
    shared.view.update(cx, |this, _| act(this));
    draw(&shared.view, cx);
}

#[gpui::test]
fn issue_1251_every_close_of_a_tab_names_the_program_it_hides(cx: &mut TestAppContext) {
    let ways: [(&str, Way); 6] = [
        ("×", |shared, cx| {
            tap(&shared.view, cx, "shell-tab-close-0");
        }),
        ("middle click", |_, cx| {
            let at = bounds(cx, "shell-tab-body-0");
            let at = at.unwrap_or_else(|| panic!("no tab")).center();
            cx.simulate_mouse_down(at, MouseButton::Middle, Modifiers::none());
            cx.simulate_mouse_up(at, MouseButton::Middle, Modifiers::none());
        }),
        ("tab menu", |shared, cx| {
            hold(&shared.view, cx, "shell-tab-body-0");
            tap(&shared.view, cx, "shell-tab-menu-close");
        }),
        ("Close Tab", |shared, cx| {
            send(shared, cx, |this| {
                let _ = this.run_action(Command::CloseTab);
            });
        }),
        ("Close Pane", |shared, cx| {
            send(shared, cx, |this| {
                let _ = this.run_action(Command::ClosePane);
            });
        }),
        ("its agent row", |shared, cx| {
            send(shared, cx, |this| {
                let shown = this.close_shown();
                let _ = this.ask_close_terminal(shown, "t1", "zsh", None);
            });
        }),
    ];
    let (shared, cx) = hiding(cx);
    let poll = |cx: &mut VisualTestContext| {
        let states = [("t1", "shell"), ("t2", "shell"), ("t9", "program")];
        list(&shared.view, cx, &states);
        redraw(cx);
    };
    for (name, way) in ways {
        poll(cx);
        way(&shared, cx);
        let question = question(&shared, cx).unwrap_or_else(|| panic!("{name}: no question"));
        assert!(question.starts_with("Close tab"), "{name}: {question}");
        assert!(
            question.contains("A program is running"),
            "{name}: {question}"
        );
        assert!(question.contains("hidden pane"), "{name}: {question}");
        assert!(question.contains("vim"), "{name}: {question}");
        assert_eq!(running(&shared), ["t1", "t2", "t9"], "{name}: asked only");
        tap(&shared.view, cx, "close-ask-cancel");
        assert_eq!(running(&shared), ["t1", "t2", "t9"], "{name}: cancelled");
    }
    poll(cx);
    tap(&shared.view, cx, "shell-tab-close-0");
    tap(&shared.view, cx, "close-ask-confirm");
    shared.until(cx, "one tab", |this| this.core_tabs().len() == 1);
    assert_eq!(running(&shared), ["t2"], "the hidden pane ended with it");
}

/// The worker has the last word: a pane hidden since the question, or a close
/// that did not know of it, ends nothing.
#[gpui::test]
fn issue_1251_no_close_ends_a_hidden_pane_nobody_was_asked_about(cx: &mut TestAppContext) {
    let (shared, cx) = hiding(cx);
    for command in [
        CoreCommand::CloseTab("a".into()),
        CoreCommand::ClosePane("t1".into()),
        CoreCommand::CloseTerminal("t1".into()),
    ] {
        shared.view.update(cx, |this, _| {
            this.terminal.live.status.clear();
            this.core_command(command);
        });
        shared.until(cx, "the refusal", |this| {
            this.terminal.live.status.contains("hides")
        });
        assert_eq!(running(&shared), ["t1", "t2", "t9"]);
    }
}
