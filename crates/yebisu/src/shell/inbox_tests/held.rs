//! Banners between an agent's news and its telling, and hosts that come,
//! go and share names (docs/parity.md).
use super::{core::report, *};
use crate::{
    notifications::{Route, Topic},
    shell::{
        inbox::{actions::AgentTarget, tabs},
        search::tests as peer,
        sidebar::tests::agent_menu::{end_herdr2, herdr2, wait_for},
    },
};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    time::Duration,
};
use yebisu_parity::inbox::{AgentKey, Group, Herdr, Row};

const FIRST: &str = "inbox-banner-0";

fn toast(view: &Entity<Smoke>, cx: &mut VisualTestContext, delay: u16) {
    view.update(cx, |this, _| {
        this.notifications.policy.route = Route::Toast;
        this.notifications.policy.blocked_delay = delay;
    });
}

fn wait(view: &Entity<Smoke>, cx: &mut VisualTestContext, seconds: u64) -> bool {
    cx.executor().advance_clock(Duration::from_secs(seconds));
    tick(view, cx);
    cx.debug_bounds(FIRST).is_some()
}

/// The agent the person looks at needs no banner: not when its delay is
/// over, and not when it came to the front after its banner.
#[gpui::test]
fn no_banner_stands_for_the_agent_in_front(cx: &mut TestAppContext) {
    for looks in [true, false] {
        let (view, _receipts, cx) = peer::terminal(cx);
        toast(&view, cx, 30);
        let look = |cx: &mut VisualTestContext, looks: bool| {
            view.update(cx, |this, cx| {
                this.shell.inbox.note_window(looks);
                let viewed = this.viewed_agents();
                assert_eq!(viewed.iter().any(|key| key.pane == "w1:p1"), looks);
                this.poll_inbox(cx);
            });
            cx.run_until_parked();
            cx.debug_bounds(FIRST).is_some()
        };
        for (status, seq) in [(AgentStatus::Working, 50), (AgentStatus::Blocked, 51)] {
            view.update(cx, |this, _| {
                let live = &mut this.terminal.live;
                let snap = live.snapshot.clone().unwrap_or_else(|| panic!("snapshot"));
                let mut snap = (*snap).clone();
                for agent in &mut snap.agents {
                    if agent.pane_id == "w1:p1" {
                        agent.agent_status = status;
                        agent.state_change_seq = seq;
                    }
                }
                live.snapshot = Some(Arc::new(snap));
                this.note_inbox_update();
            });
            assert!(!look(cx, false), "it is held");
        }
        cx.executor().advance_clock(Duration::from_secs(31));
        assert_eq!(look(cx, looks), !looks);
        assert!(!look(cx, true), "the person looks at it now");
    }
}

/// The same for what Herdr 2 posts to the system.
#[gpui::test]
fn nothing_is_posted_for_the_agent_in_front(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-system-front");
    tick(&view, cx);
    seen::focus_t2(&view, cx);
    wait_for(&view, cx, "t2 looked at", |this| {
        this.viewed_agents()
            .iter()
            .any(|key| key.pane.ends_with("t2"))
    });
    toast(&view, cx, 30);
    let mut told = Vec::new();
    for looks in [true, false] {
        view.update(cx, |this, _| {
            this.notifications.policy.route = Route::System;
        });
        for state in ["working", "blocked"] {
            // Nobody looked at it yet when it asks.
            view.update(cx, |this, _| this.shell.inbox.unasked = true);
            let status = json!({"app": "claude", "state": state, "title": "agent t2"});
            report(&view, cx, status);
        }
        // The app's own timer may poll as soon as the delay is over.
        view.update(cx, |this, _| this.shell.inbox.unasked = !looks);
        cx.executor().advance_clock(Duration::from_secs(31));
        told.push(view.update(cx, |this, cx| {
            this.shell.inbox.note_window(true);
            let viewed = this.viewed_agents();
            assert_eq!(viewed.iter().any(|key| key.pane.ends_with("t2")), looks);
            this.poll_inbox(cx);
            this.collect_notifications(cx);
            this.notifications.sent.len()
        }));
    }
    end_herdr2(&view, cx, &root);
    assert_eq!(told, [0, 1]);
}

/// A host that was away for a moment: the agent still waits, so it is told.
/// One that went on, or that another daemon lists, is not.
#[gpui::test]
fn a_held_banner_survives_a_reconnect(cx: &mut TestAppContext) {
    for (back, same, told) in [
        (AgentStatus::Blocked, true, true),
        (AgentStatus::Working, true, false),
        (AgentStatus::Blocked, false, false),
    ] {
        let (view, cx) = window(cx, 1200.);
        toast(&view, cx, 30);
        let say = |cx: &mut VisualTestContext, status, seq| {
            says(&view, cx, "a", &[agent("w1:p1", "One", status, seq)]);
        };
        say(cx, AgentStatus::Working, 1);
        say(cx, AgentStatus::Blocked, 2);
        view.update(cx, |this, _| {
            let host = this.board.hidden.get_mut("a");
            host.unwrap_or_else(|| panic!("host")).live.connected = false;
            this.note_inbox_update();
        });
        assert!(!wait(&view, cx, 20));
        assert!(!wait(&view, cx, 15), "nothing is known of it now");
        if same {
            say(cx, back, if told { 2 } else { 3 });
        } else {
            view.update(cx, |this, _| {
                let mut snap = snapshot(&[agent("w1:p1", "One", back, 2)]);
                snap.boot_id = "another-daemon".into();
                let host = this.board.hidden.get_mut("a");
                let live = &mut host.unwrap_or_else(|| panic!("host")).live;
                live.connected = true;
                live.snapshot = Some(Arc::new(snap));
                this.note_inbox_update();
            });
        }
        assert_eq!(wait(&view, cx, 0), told, "{back:?} {same}");
    }
}

/// Two hosts have an agent `w1:p1`: muting one leaves the other, and an
/// agent that ended takes its mute with it.
#[gpui::test]
fn a_mute_is_one_agents_of_one_host(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    toast(&view, cx, 0);
    let mut seq = 0;
    let mut asks = |cx: &mut VisualTestContext, host: &str| {
        for status in [AgentStatus::Working, AgentStatus::Blocked] {
            seq += 1;
            says(&view, cx, host, &[agent("w1:p1", "One", status, seq)]);
        }
        let told = cx.debug_bounds(FIRST).is_some();
        view.update(cx, |this, _| this.shell.inbox.banners = Default::default());
        told
    };
    assert!(asks(cx, "a") && asks(cx, "b"));
    view.update(cx, |this, cx| {
        let id = id("a", HerdrKind::Herdr1, "w1:p1");
        let boot = this.agent_epoch(&id);
        let target = AgentTarget {
            id,
            boot: boot.clone(),
            generation: 0,
            epoch: boot,
        };
        let muted = this.mute_agent(&target, true, cx);
        muted.unwrap_or_else(|error| panic!("{error}"));
    });
    assert!(!asks(cx, "a"));
    assert!(asks(cx, "b"));
    says(
        &view,
        cx,
        "a",
        &[agent("w1:p2", "Two", AgentStatus::Idle, 1)],
    );
    view.update(cx, |this, cx| {
        this.sidebar_rows("");
        cx.notify();
    });
    assert!(asks(cx, "a"), "another agent in a pane of the same name");
}

/// Mute and Quiet hours hold for what a Herdr 2 agent posts to the system.
#[gpui::test]
fn a_herdr2_agent_posts_nothing_when_muted(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-system-mute");
    let mut told = Vec::new();
    for (muted, quiet) in [(true, None), (false, Some((0, 1440))), (false, None)] {
        view.update(cx, |this, _| {
            let policy = &mut this.notifications.policy;
            policy.route = Route::System;
            policy.muted = muted;
            policy.quiet = quiet;
        });
        for state in ["working", "blocked"] {
            let status = json!({"app": "claude", "state": state, "title": "agent t2"});
            report(&view, cx, status);
        }
        told.push(view.update(cx, |this, cx| {
            this.collect_notifications(cx);
            this.notifications.sent.len()
        }));
    }
    end_herdr2(&view, cx, &root);
    assert_eq!(told, [0, 0, 1]);
}

/// A program's name is host text: no control and no direction mark of it
/// reaches the banner.
#[gpui::test]
fn a_commands_name_cannot_reorder_its_banner(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-command-text");
    toast(&view, cx, 0);
    let names = view.update(cx, |this, cx| {
        this.notifications.policy.commands = true;
        let core = this.terminal.core.as_ref();
        let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
        mailbox.publish_command("t2", "car\u{202e}go\u{1b}\u{2066}");
        this.note_inbox_update();
        this.poll_inbox(cx);
        this.shell.inbox.banners.names()
    });
    end_herdr2(&view, cx, &root);
    assert_eq!(names, ["cargo"]);
}

/// News in a flood is bounded, held or drawn, and so is what the system is
/// still to be given.
#[gpui::test]
fn a_flood_of_news_is_bounded(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let panes = (0..300).map(|n| format!("w1:p{n}")).collect::<Vec<_>>();
    let flood = |cx: &mut VisualTestContext, status, seq| {
        let agents = panes.iter().map(|pane| agent(pane, pane, status, seq));
        says(&view, cx, "a", &agents.collect::<Vec<_>>());
    };
    for (delay, seq) in [(30, 1), (0, 3)] {
        toast(&view, cx, delay);
        flood(cx, AgentStatus::Working, seq);
        flood(cx, AgentStatus::Blocked, seq + 1);
        let (shown, held) = view.read_with(cx, |this, _| this.shell.inbox.banners.sizes());
        assert!(shown <= 64 && held <= 64, "{shown} {held}");
        assert!(shown + held > 0);
    }
    view.update(cx, |this, _| {
        for n in 0..300 {
            for topic in [Topic::NeedsYou, Topic::Finished, Topic::Command] {
                this.notifications.post_plain(topic, &format!("a\0t{n}"));
            }
        }
        assert!(
            this.notifications.waiting_posts() <= 3,
            "one for each topic"
        );
    });
}

/// The icon does not count the agents of a host that went away.
#[gpui::test]
fn the_badge_drops_a_host_that_went_away(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    view.update(cx, |this, _| {
        this.notifications.policy.badge = true;
        let set = move |count| record.borrow_mut().push(count);
        this.notifications.badge.record(set);
    });
    for host in ["a", "b"] {
        let agents = [agent("w1:p1", "One", AgentStatus::Blocked, 1)];
        says(&view, cx, host, &agents);
    }
    view.update(cx, |this, cx| {
        this.poll_badge();
        let host = this.board.hidden.get_mut("a");
        host.unwrap_or_else(|| panic!("host")).live.connected = false;
        this.note_inbox_update();
        this.poll_inbox(cx);
        this.poll_badge();
        this.forget_inbox_host("b", cx);
        this.board.hidden.remove("b");
        this.note_inbox_update();
        this.poll_inbox(cx);
        this.poll_badge();
    });
    assert_eq!(*seen.borrow(), [2, 1, 0]);
}

fn row(pane: usize, group: Group) -> Row {
    Row {
        key: AgentKey {
            host: "a".into(),
            herdr: Herdr::One,
            pane: pane.to_string(),
        },
        epoch: String::new(),
        group,
        unread: false,
        pinned: false,
        title: String::new(),
        place: String::new(),
        detail: None,
        progress: None,
        since_ms: 0,
    }
}

/// The Inbox is grouped at every draw: each agent's tab is looked up once,
/// not once for each other agent.
#[test]
fn many_agents_are_grouped_in_one_pass() {
    let agents = 900;
    let rows = (0..agents).map(|n| row(n, Group::Working)).collect();
    let sections = [(Group::Working, rows)];
    let looked = Cell::new(0);
    let tab = |row: &Row| {
        looked.set(looked.get() + 1);
        let pane = row.key.pane.parse::<u64>().unwrap_or(0);
        Some(("a".to_owned(), "w1".to_owned(), pane % 90))
    };
    let drawn = tabs::entries(&sections, tab, &BTreeSet::new());
    assert_eq!(drawn[0].1.len(), 90);
    assert_eq!(looked.get(), agents);
}

/// A group's number is its agents, whether a tab's are folded or not.
#[test]
fn a_heading_counts_agents_and_not_folds() {
    let waiting = vec![row(0, Group::NeedsYou)];
    let working = (1..5).map(|n| row(n, Group::Working)).collect();
    let sections = [(Group::NeedsYou, waiting), (Group::Working, working)];
    let key = ("a".to_owned(), "w1".to_owned(), 1);
    let tab = |_: &Row| Some(key.clone());
    for open in [BTreeSet::new(), BTreeSet::from([key.clone()])] {
        let drawn = tabs::entries(&sections, tab, &open);
        let counts = drawn.iter().map(|(_, entries)| tabs::agents_in(entries));
        assert_eq!(counts.collect::<Vec<_>>(), [1, 4], "{open:?}");
    }
}

/// A close that could not be done brings nothing new to the front, and text
/// from the software keyboard is the person as a key is.
#[gpui::test]
fn only_a_real_close_leaves_what_is_in_front_unread(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    view.update(cx, |this, _| {
        this.terminal.live.connected = false;
        let closed = this.run_action(sheprd_commands::Command::ClosePane);
        assert!(closed.is_err());
        assert!(!this.shell.inbox.unasked, "nothing was closed");
        this.terminal.live.connected = true;
        let asked = this.run_action(sheprd_commands::Command::ClosePane);
        asked.unwrap_or_else(|error| panic!("{error}"));
        assert!(!this.shell.inbox.unasked, "only the question is there");
        let closed = this.confirm_close();
        closed.unwrap_or_else(|error| panic!("{error}"));
        assert!(this.shell.inbox.unasked);
        this.terminal.navigating = None;
    });
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            let text = gpui::EntityInputHandler::replace_text_in_range;
            text(this, None, "y", window, cx);
            assert!(!this.shell.inbox.unasked, "the person answered");
        });
    });
}

/// A close that the host refused, or that was lost with the link, leaves the
/// agent in front that the person had chosen: it is still looked at.
#[gpui::test]
fn a_close_that_did_nothing_keeps_the_agent_in_front_seen(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = peer::terminal(cx);
    view.update(cx, |this, _| {
        this.shell.inbox.note_window(true);
        let seen = this.viewed_agents();
        assert!(seen.iter().any(|key| key.pane == "w1:p1"));
        this.run_action(sheprd_commands::Command::ClosePane)
            .unwrap_or_else(|error| panic!("{error}"));
        this.confirm_close()
            .unwrap_or_else(|error| panic!("{error}"));
        // The host said no: the same pane stays in front.
        this.terminal.navigating = None;
        assert_eq!(this.viewed_agents(), seen);
        // It did close: the next pane was not chosen.
        let live = &mut this.terminal.live;
        let snap = live.snapshot.clone().unwrap_or_else(|| panic!("snapshot"));
        let mut snap = (*snap).clone();
        snap.focused_pane_id = Some("w2:p2".into());
        live.snapshot = Some(Arc::new(snap));
        assert!(this.viewed_agents().is_empty());
    });
}

/// Deleting a host leaves none of its tabs open in the Inbox.
#[gpui::test]
fn a_deleted_host_leaves_no_open_tab(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    view.update(cx, |this, cx| {
        for list in ["a", "a\0work", "b"] {
            let key = (list.to_owned(), "w1".to_owned(), 1);
            this.shell.inbox.open_tabs.insert(key);
        }
        this.forget_inbox_host("a", cx);
        let left = this.shell.inbox.open_tabs.iter();
        let left = left.map(|(list, ..)| list.as_str()).collect::<Vec<_>>();
        assert_eq!(left, ["b"]);
    });
}
