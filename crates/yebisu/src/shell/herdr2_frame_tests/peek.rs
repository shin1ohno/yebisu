//! herdr-app issue 170: a look at an agent that has no tab ends without
//! ending the agent.
use crate::{
    app::Smoke,
    shell::sidebar::tests::agent_menu::{H2_ROW, end_herdr2, focused, herdr2, middle, wait_for},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use sheprd_commands::Command;

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = middle(cx, id);
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn tabs(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<Vec<String>> {
    view.read_with(cx, |this, _| {
        let tabs = this.core_tabs().into_iter();
        tabs.map(|tab| tab.panes).collect()
    })
}

fn look(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    click(cx, H2_ROW);
    wait_for(view, cx, "t2 is shown", |this| {
        focused(this).as_deref() == Some("t2")
    });
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn back(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait_for(view, cx, "t1 is back", |this| {
        focused(this).as_deref() == Some("t1")
    });
    assert_eq!(
        tabs(view, cx),
        [["t3"], ["t1"]],
        "the tabs are as they were"
    );
    view.read_with(cx, |this, _| {
        assert!(this.shell.panes.close.is_none(), "nothing was asked");
    });
}

#[gpui::test]
fn issue_170_esc_is_the_agents_and_close_goes_back(cx: &mut TestAppContext) {
    let (view, receipts, root, cx) = herdr2(cx, "peek");
    assert_eq!(tabs(&view, cx), [["t3"], ["t1"]]);
    look(&view, cx);
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    let written = receipts.recv_timeout(std::time::Duration::from_secs(5));
    let (_, bytes) = written.unwrap_or_else(|error| panic!("Esc: {error}"));
    assert_eq!(bytes, [0x1b]);
    assert_eq!(
        view.read_with(cx, |this, _| focused(this)).as_deref(),
        Some("t2"),
        "Esc closed nothing"
    );
    // The key of Close Pane, then the tab's ×; t2 opens again after each,
    // so it still runs.
    for key in [true, false] {
        if key {
            let close = crate::actions::catalog(&Default::default());
            let close = close
                .iter()
                .find(|row| row.info.command == Command::ClosePane);
            let keys = close.unwrap_or_else(|| panic!("Close Pane")).shortcuts[0];
            cx.simulate_keystrokes(keys);
        } else {
            click(cx, "shell-tab-close-2");
        }
        back(&view, cx);
        assert!(receipts.try_recv().is_err(), "nothing was typed");
        look(&view, cx);
    }
    end_herdr2(&view, cx, &root);
}

/// Going to another tab keeps the look as a tab: Close Tab is Close Tab.
#[gpui::test]
fn issue_170_a_look_that_is_left_for_another_tab_stays(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "peek-keep");
    look(&view, cx);
    let t2 = ["t2".to_owned()];
    assert!(view.read_with(cx, |this, _| this.peeks_at(&t2)));
    // A second tap on the same row changes nothing.
    click(cx, H2_ROW);
    assert!(view.read_with(cx, |this, _| this.peeks_at(&t2)));
    click(cx, "shell-tab-1");
    wait_for(&view, cx, "t1 is shown", |this| {
        focused(this).as_deref() == Some("t1")
    });
    assert!(!view.read_with(cx, |this, _| this.peeks_at(&t2)));
    assert_eq!(tabs(&view, cx), [["t3"], ["t1"], ["t2"]]);
    end_herdr2(&view, cx, &root);
}
