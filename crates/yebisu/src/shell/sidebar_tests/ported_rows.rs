//! The rows other work added to the sidebar, for a person with a keyboard:
//! helpers that are only looked at, and terminals of other machines.
use super::{
    agent_menu::{end_herdr2, focused, herdr2, middle, settle, wait_for},
    keyboard_cursor::{CURSOR, focus, keys},
};
use crate::{
    app::Smoke,
    core::kin::{Fact, Facts},
    shell::{herdr2_frame::CoreStatus, pane_map::sheet::Shown},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use serde_json::json;
use sheprd_commands::Command;

/// Lists `terminals` of the connected core: an address, whether an agent
/// runs in it, and the terminal that started it.
fn publish(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    terminals: &[(&str, bool, Option<&str>)],
) {
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
        let status = |(address, agent, _): &(&str, bool, Option<&str>)| CoreStatus {
            address: (*address).into(),
            status: agent.then(|| {
                let title = format!("agent {address}");
                let status = json!({"app": "claude", "state": "working", "title": title});
                serde_json::from_value(status).unwrap_or_else(|e| panic!("status: {e}"))
            }),
        };
        mailbox.publish(terminals.iter().map(status).collect());
        let fact = |(address, _, parent): &(&str, bool, Option<&str>)| {
            let parent = parent.map(str::to_owned);
            let fact = Fact {
                parent,
                ..Fact::default()
            };
            ((*address).to_owned(), fact)
        };
        mailbox.publish_facts(terminals.iter().map(fact).collect::<Facts>());
        cx.notify();
    });
    settle(view, cx);
}

/// Runs `command`, which must take the person to `to`: in the sheet that looks
/// at a helper, which is closed again, or in front.
fn step(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command, to: &str) {
    view.update(cx, |this, cx| {
        this.run_agent_command(command, cx)
            .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    });
    settle(view, cx);
    let looked = view.read_with(cx, |this, _| {
        let open = this.shell.pane_map.open.as_ref();
        open.map(|open| open.shown.clone())
    });
    if let Some(looked) = looked {
        assert_eq!(looked, Shown::Peek(to.to_owned()), "{command:?}");
        cx.update(|window, cx| view.update(cx, |this, cx| this.close_pane_map(window, cx)));
    } else {
        let what = format!("{command:?} to {to}");
        wait_for(view, cx, &what, |this| focused(this).as_deref() == Some(to));
    }
    settle(view, cx);
}

/// herdr-app issue 1518: a helper in no tab is only looked at, so the agent
/// in front stays there. The next step goes on from the helper.
#[gpui::test]
fn issue_1518_the_steps_go_on_after_a_helper_that_is_looked_at(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "step-look");
    let list = [
        ("t1", true, None),
        ("t2", true, Some("t1")),
        ("t3", true, None),
    ];
    publish(&view, cx, &list);
    for to in ["t2", "t3", "t1", "t2"] {
        step(&view, cx, Command::NextAgent, to);
    }
    for to in ["t1", "t3", "t2", "t1"] {
        step(&view, cx, Command::PreviousAgent, to);
    }
    // Going to an agent by hand, and to the one in front, starts there again.
    step(&view, cx, Command::NextAgent, "t2");
    let front = r"sidebar-core-agent-pro-dev-yebisu\u{0}t1";
    let at = middle(cx, front);
    cx.simulate_click(at, Modifiers::none());
    settle(&view, cx);
    step(&view, cx, Command::PreviousAgent, "t3");
    end_herdr2(&view, cx, &root);
}

/// The keyboard goes over the terminals of other machines where they are
/// drawn, and Return opens one as a tap does (issues 1824 and 1702).
#[gpui::test]
fn issue_1824_the_keys_reach_the_terminals_of_other_machines(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "keys-machine");
    let machines = (0..8).map(|n| format!("boss/t{n}")).collect::<Vec<_>>();
    let mut list = vec![("t1", false, None), ("t2", true, None), ("t3", false, None)];
    list.extend(machines.iter().map(|name| (name.as_str(), false, None)));
    publish(&view, cx, &list);
    focus(&view, cx);
    keys(&view, cx, "cmd-shift-l");
    let bounds = |cx: &mut VisualTestContext, id: &str| {
        cx.debug_bounds(Box::leak(id.to_owned().into_boxed_str()))
    };
    assert!(bounds(cx, CURSOR).is_some());
    let row = |n: usize| format!("sidebar-machine-pro-dev-boss/t{n}");
    let drawn = (0..8).filter(|n| bounds(cx, &row(*n)).is_some()).count();
    assert_eq!(drawn, 6, "the rest is in Search");
    keys(&view, cx, "up up up up");
    for n in 0..drawn {
        keys(&view, cx, "down");
        let at = bounds(cx, CURSOR);
        assert!(at.is_some() && at == bounds(cx, &row(n)), "row {n}: {at:?}");
    }
    keys(&view, cx, "down");
    assert_eq!(
        bounds(cx, CURSOR),
        bounds(cx, r"sidebar-core-agent-pro-dev-yebisu\u{0}t2")
    );
    // A folded section has none of them.
    view.update(cx, |this, _| this.shell.sidebar.hosts_folded = true);
    keys(&view, cx, "up");
    assert_eq!(
        bounds(cx, CURSOR),
        bounds(cx, r"sidebar-core-agent-pro-dev-yebisu\u{0}t2")
    );
    end_herdr2(&view, cx, &root);
}
