//! herdr-app issue 170: a look at an agent that has no tab ends without
//! ending the agent.
use crate::{
    app::Smoke,
    shell::sidebar::tests::agent_menu::{
        H2_ROW, end_herdr2, focused, herdr2, herdr2_on, middle, settle, start_session, wait_for,
    },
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

/// The tab's × on `t2`, wherever its tab is.
fn close_t2(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let at = tabs(view, cx).iter().position(|tab| tab == &["t2"]);
    let at = at.unwrap_or_else(|| panic!("the tab of t2"));
    click(cx, format!("shell-tab-close-{at}").leak());
}

/// Neither a second tap on the tab that is looked at, nor a link that drops
/// and comes back, makes its × end the agent.
#[gpui::test]
fn a_look_stays_one_over_a_tap_on_its_tab_and_a_reconnect(cx: &mut TestAppContext) {
    let core = crate::core_mock::Host::default();
    let (view, _receipts, root, cx) = herdr2_on(cx, "peek-again", &[], &core);
    look(&view, cx);
    click(cx, "shell-tab-2");
    settle(&view, cx);
    close_t2(&view, cx);
    back(&view, cx);
    assert!(core.live().contains(&"t2".to_owned()), "t2 runs on");
    look(&view, cx);
    let _again = start_session(&view, cx, "yebisu", &root, &core);
    wait_for(&view, cx, "t2 is shown again", |this| {
        focused(this).as_deref() == Some("t2")
    });
    settle(&view, cx);
    close_t2(&view, cx);
    back(&view, cx);
    assert!(core.live().contains(&"t2".to_owned()), "t2 runs on");
    // The look is over: a tab of its own that t2 gets later is no look.
    view.update(cx, |this, cx| this.poll_terminal(cx));
    assert!(view.read_with(cx, |this, _| this.shell.peek.is_none()));
    end_herdr2(&view, cx, &root);
}

/// The earlier terminal ended meanwhile: the look goes to another tab, and
/// with no other tab it stays a look. The agent runs on in both cases.
#[gpui::test]
fn a_look_without_its_way_back_never_ends_the_agent(cx: &mut TestAppContext) {
    let core = crate::core_mock::Host::default();
    let (view, _receipts, root, cx) = herdr2_on(cx, "peek-ended", &[], &core);
    look(&view, cx);
    let gone = |view: &Entity<Smoke>, cx: &mut VisualTestContext, address: &str| {
        // Another client closes the terminal and its tab here.
        let id = view.read_with(cx, |this, _| {
            let mut tabs = this.core_tabs().into_iter();
            let tab = tabs.find(|tab| tab.panes == [address]);
            tab.unwrap_or_else(|| panic!("{address}")).id
        });
        view.update(cx, |this, _| {
            this.try_core_command(crate::core::Command::CloseTab(id))
                .unwrap_or_else(|error| panic!("{error}"));
        });
        wait_for(view, cx, "it is closed", |this| {
            this.core_tabs().iter().all(|tab| tab.panes != [address])
        });
        settle(view, cx);
    };
    gone(&view, cx, "t1");
    close_t2(&view, cx);
    wait_for(&view, cx, "the other tab", |this| {
        focused(this).as_deref() == Some("t3") && this.core_tabs().len() == 1
    });
    assert!(core.live().contains(&"t2".to_owned()), "t2 runs on");
    settle(&view, cx);
    look(&view, cx);
    gone(&view, cx, "t3");
    for _ in 0..2 {
        close_t2(&view, cx);
        for _ in 0..20 {
            settle(&view, cx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(tabs(&view, cx), [["t2"]], "nothing else to draw");
        assert!(core.live().contains(&"t2".to_owned()), "t2 runs on");
    }
    end_herdr2(&view, cx, &root);
}

/// Another machine's agent opened in a session that was not on screen is only
/// looked at too.
#[gpui::test]
fn a_look_in_another_session_does_not_end_the_agent(cx: &mut TestAppContext) {
    use crate::shell::herdr2_frame::sidebar::{CoreRow, herdr2_hosts};
    let (view, _receipts, root, cx) = herdr2(cx, "peek-session");
    let core = crate::core_mock::Host::default();
    core.set_live(&["t1", "box/t7"]);
    view.update(cx, |this, cx| {
        let open = this.terminal.core.as_ref();
        let list = br#"["setup",["c0ffee",[{"address":"t1","state":"live"},{"address":"box/t7","state":"live","status":{"state":"working","app":"codex"}}]]]"#;
        open.unwrap_or_else(|| panic!("core"))
            .publish_discovery(Some(&root), "pro-dev", list)
            .unwrap_or_else(|error| panic!("catalog: {error}"));
        let mut rows = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden);
        let row = rows.remove(0);
        let (peer, _) = core.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
        this.terminal.core_test_backend = Some(peer);
        let agent = CoreRow::Agent("setup\0box/t7".into());
        this.open_herdr2_row(&row.host, &row.boot, row.generation, agent, cx)
            .unwrap_or_else(|error| panic!("open: {error}"));
    });
    wait_for(&view, cx, "box/t7 is shown", |this| {
        focused(this).as_deref() == Some("box/t7")
    });
    settle(&view, cx);
    let at = tabs(&view, cx).iter().position(|tab| tab == &["box/t7"]);
    let at = at.unwrap_or_else(|| panic!("the tab"));
    click(cx, format!("shell-tab-close-{at}").leak());
    wait_for(&view, cx, "the session's own tab", |this| {
        focused(this).as_deref() == Some("t1")
    });
    assert!(core.live().contains(&"box/t7".to_owned()), "it runs on");
    end_herdr2(&view, cx, &root);
}

/// The host lists `t2` as an agent and the others as shells. The worker takes
/// the names of the tabs from that list later, which moves what is pressed.
fn list_agent(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let all = [("t1", "shell"), ("t2", "agent"), ("t3", "shell")];
    crate::shell::close_ask::tests::list(view, cx, &all);
    wait_for(view, cx, "the tabs' names", |this| {
        this.core_tabs().iter().all(|tab| tab.label == "zsh")
    });
    settle(view, cx);
}

/// A look that became a tab, because the person went to another tab or
/// yebisu started again, asks before any close ends its agent, whatever the
/// setting for plain shells says (F25).
#[gpui::test]
fn issue_170_a_former_look_asks_before_its_agent_ends(cx: &mut TestAppContext) {
    use crate::shell::close_ask::tests::{hold, tap};
    let core = crate::core_mock::Host::default();
    let (view, _receipts, root, cx) = herdr2_on(cx, "peek-former", &[], &core);
    view.update(cx, |this, _| this.shell.close.shells_at_once = true);
    look(&view, cx);
    for restarted in [false, true] {
        if restarted {
            view.update(cx, |this, _| this.shell.peek = None);
            let _again = start_session(&view, cx, "yebisu", &root, &core);
        } else {
            click(cx, "shell-tab-1");
            wait_for(&view, cx, "t1 is shown", |this| {
                focused(this).as_deref() == Some("t1")
            });
            click(cx, H2_ROW);
        }
        wait_for(&view, cx, "t2 is shown", |this| {
            focused(this).as_deref() == Some("t2")
        });
        list_agent(&view, cx);
        let at = tabs(&view, cx).iter().position(|tab| tab == &["t2"]);
        let at = at.unwrap_or_else(|| panic!("the tab of t2"));
        for way in ["x", "tab menu", "row menu", "Close Tab", "Close Pane"] {
            match way {
                "x" => close_t2(&view, cx),
                "tab menu" => {
                    hold(&view, cx, &format!("shell-tab-{at}"));
                    tap(&view, cx, "shell-tab-menu-close");
                }
                "row menu" => {
                    hold(&view, cx, H2_ROW);
                    tap(&view, cx, "sidebar-agent-close");
                }
                _ => view.update(cx, |this, _| {
                    let command = match way {
                        "Close Tab" => Command::CloseTab,
                        _ => Command::ClosePane,
                    };
                    this.run_action(command)
                        .unwrap_or_else(|error| panic!("{way}: {error}"));
                }),
            }
            settle(&view, cx);
            view.update(cx, |this, _| {
                assert!(this.close_question_open(), "{way}, {restarted}: asked");
                this.shell.close.ask = None;
                this.shell.panes.close = None;
            });
            settle(&view, cx);
            assert!(core.live().contains(&"t2".to_owned()), "{way}: t2 runs on");
        }
    }
    end_herdr2(&view, cx, &root);
}

/// The same in a compact window, which closes from the tab list, the drawer
/// and the menu.
#[gpui::test]
fn issue_170_a_former_look_asks_in_a_compact_window(cx: &mut TestAppContext) {
    use crate::shell::close_ask::tests::{hold, tap};
    let core = crate::core_mock::Host::default();
    let (view, _receipts, root, cx) = herdr2_on(cx, "peek-compact", &[], &core);
    view.update(cx, |this, _| this.shell.close.shells_at_once = true);
    look(&view, cx);
    click(cx, "shell-tab-1");
    wait_for(&view, cx, "t1 is shown", |this| {
        focused(this).as_deref() == Some("t1")
    });
    click(cx, H2_ROW);
    wait_for(&view, cx, "t2 is shown", |this| {
        focused(this).as_deref() == Some("t2")
    });
    // The narrowest window with a rail and tabs, then the compact layout.
    for (width, ways) in [
        (420., ["x", "tab menu", "Close tab", "Close pane"]),
        (340., ["tab list", "drawer", "Close tab", "Close pane"]),
    ] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(900.)));
        settle(&view, cx);
        let compact = view.read_with(cx, |this, _| this.compact_active());
        assert_eq!(compact, width < 400.);
        list_agent(&view, cx);
        let at = tabs(&view, cx).iter().position(|tab| tab == &["t2"]);
        let at = at.unwrap_or_else(|| panic!("the tab of t2"));
        for way in ways {
            match way {
                "x" => close_t2(&view, cx),
                "tab menu" => {
                    hold(&view, cx, &format!("shell-tab-{at}"));
                    tap(&view, cx, "shell-tab-menu-close");
                }
                "tab list" => {
                    tap(&view, cx, "shell-compact-tab-switcher");
                    hold(&view, cx, &format!("shell-compact-tab-{at}"));
                    tap(&view, cx, "shell-tab-menu-close");
                }
                "drawer" => {
                    view.update(cx, |this, _| assert!(this.toggle_compact_sidebar()));
                    hold(&view, cx, H2_ROW);
                    tap(&view, cx, "sidebar-agent-close");
                }
                "Close tab" if compact => {
                    tap(&view, cx, "shell-compact-more-actions");
                    tap(&view, cx, "shell-overflow-item-Close tab");
                }
                _ => view.update(cx, |this, _| {
                    let command = match way {
                        "Close tab" => Command::CloseTab,
                        _ => Command::ClosePane,
                    };
                    this.run_action(command)
                        .unwrap_or_else(|error| panic!("{way}: {error}"));
                }),
            }
            settle(&view, cx);
            view.update(cx, |this, _| {
                assert!(this.close_question_open(), "{width} {way}: asked");
            });
            cx.simulate_keystrokes("escape");
            settle(&view, cx);
            view.update(cx, |this, _| {
                assert!(!this.close_question_open(), "{width} {way}: cancelled");
                this.close_list_over_terminal();
            });
            settle(&view, cx);
            assert!(core.live().contains(&"t2".to_owned()), "{way}: t2 runs on");
        }
    }
    end_herdr2(&view, cx, &root);
}

/// A helper opened from the sheet that looks at it is a tab: its close asks,
/// and closing the sheet ends nothing.
#[gpui::test]
fn a_helper_opened_from_its_sheet_asks_before_it_ends(cx: &mut TestAppContext) {
    use crate::core::kin::{Fact, Facts};
    let core = crate::core_mock::Host::default();
    let (view, _receipts, root, cx) = herdr2_on(cx, "peek-sheet", &[], &core);
    view.update(cx, |this, cx| {
        this.shell.close.shells_at_once = true;
        let session = this.terminal.core.as_ref();
        let mailbox = session.unwrap_or_else(|| panic!("core")).statuses_mailbox();
        let parent = Some("t1".into());
        let helper = Fact {
            parent,
            ..Fact::default()
        };
        mailbox.publish_facts(Facts::from([("t2".to_owned(), helper)]));
        cx.notify();
    });
    settle(&view, cx);
    for button in ["pane-map-close", "pane-map-open-tab"] {
        click(cx, H2_ROW);
        settle(&view, cx);
        assert!(view.read_with(cx, |this, _| this.pane_map_open()));
        click(cx, button);
        settle(&view, cx);
        assert!(core.live().contains(&"t2".to_owned()), "{button}");
    }
    wait_for(&view, cx, "t2 is a tab", |this| {
        focused(this).as_deref() == Some("t2")
    });
    settle(&view, cx);
    close_t2(&view, cx);
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.close_question_open()));
    assert!(core.live().contains(&"t2".to_owned()));
    end_herdr2(&view, cx, &root);
}
