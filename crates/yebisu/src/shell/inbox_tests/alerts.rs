//! Reports about alerts of agents and terminals: muting one, the delay, the
//! app icon's badge, Herdr 2's own news and long commands (docs/parity).
use super::{core::report, *};
use crate::{
    notifications::{Event, Policy, Route},
    shell::sidebar::tests::agent_menu::{
        H1_ROW, H2_ROW, Input, close_menu, end_herdr2, focused, herdr1, herdr2, menu, send, settle,
        wait_for,
    },
};
use serde_json::json;
use sheprd_client::protocol::{SemanticNotificationKind as Kind, SemanticNotificationSound};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const FIRST: &str = "inbox-banner-0";
const MUTE: &str = "sidebar-agent-mute";

fn route(view: &Entity<Smoke>, cx: &mut VisualTestContext, route: Route) {
    view.update(cx, |this, _| this.notifications.policy.route = route);
}

/// The titles handed to the system so far.
fn sent(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |this, cx| {
        for _ in 0..3 {
            this.collect_notifications(cx);
        }
        let sent = this.notifications.sent.iter();
        sent.map(|(_, title)| title.clone()).collect()
    })
}

fn state(view: &Entity<Smoke>, cx: &mut VisualTestContext, state: &str) {
    let status = json!({"app": "claude", "state": state, "title": "agent t2"});
    report(view, cx, status);
}

/// Muting one agent silences its toast, banner and sound; its row and the
/// alerts of the others stay.
#[gpui::test]
fn issue_1601_one_agent_can_be_muted(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = herdr1(cx);
    route(&view, cx, Route::Toast);
    tick(&view, cx);
    let blocked = |view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str, seq: u64| {
        view.update(cx, |this, cx| {
            for (status, seq) in [(AgentStatus::Working, seq), (AgentStatus::Blocked, seq + 1)] {
                let live = &mut this.terminal.live;
                let snap = live.snapshot.clone().unwrap_or_else(|| panic!("snapshot"));
                let mut snap = (*snap).clone();
                for agent in &mut snap.agents {
                    if agent.pane_id == pane {
                        agent.agent_status = status;
                        agent.state_change_seq = seq;
                    }
                }
                live.snapshot = Some(Arc::new(snap));
                // The agent is not in front of the person.
                this.shell.inbox.note_window(false);
                this.note_inbox_update();
                this.poll_inbox(cx);
            }
            let boot = this.terminal.live.snapshot.as_ref();
            let boot = boot.map(|snap| snap.boot_id.clone()).unwrap_or_default();
            this.notifications.invalidate();
            let pending = &mut this.terminal.live.notifications.pending;
            pending.push_back(Event {
                boot,
                pane: Some(pane.into()),
                tab: None,
                workspace: None,
                kind: Kind::NeedsAttention,
                sound: Some(SemanticNotificationSound::Request),
                received: Instant::now() - Duration::from_secs(2),
            });
            this.collect_notifications(cx);
            cx.notify();
        });
        cx.run_until_parked();
        // The host's build has no audio, so a failure may be shown as text.
        view.read_with(cx, |this, _| {
            let notes = &this.notifications;
            let told = notes.toast.is_some() || this.has_banners();
            (told, notes.sounds_for().is_some())
        })
    };
    assert_eq!(blocked(&view, cx, "w1:p1", 100), (true, true));
    view.update(cx, |this, _| this.shell.inbox.banners = Default::default());

    send(cx, H1_ROW, Input::Secondary);
    assert_eq!(menu(&view, cx)["items"][3], "mute");
    tap(cx, MUTE);
    assert_eq!(blocked(&view, cx, "w1:p1", 200), (false, false));
    let shown = rows(&view, cx);
    assert!(shown[0].starts_with("Needs you: "), "{shown:?}");
    // Another terminal of the same host, which is no muted agent.
    assert_eq!(blocked(&view, cx, "w2:p2", 300), (true, true));
    view.update(cx, |this, _| {
        this.shell.inbox.banners = Default::default();
        this.notifications.toast = None;
    });

    settle(&view, cx);
    send(cx, H1_ROW, Input::LongPress);
    assert_eq!(menu(&view, cx)["items"][3], "unmute");
    tap(cx, MUTE);
    close_menu(&view, cx);
    assert_eq!(blocked(&view, cx, "w1:p1", 400), (true, true));
}

/// `herdr.mute`, set from any Herdr client, silences a Herdr 2 agent here.
#[gpui::test]
fn issue_1601_the_mute_label_silences_a_herdr2_agent(cx: &mut TestAppContext) {
    let mut told = Vec::new();
    for label in ["1", ""] {
        let (view, _receipts, root, cx) = herdr2(cx, "inbox-mute-label");
        route(&view, cx, Route::Toast);
        for state in ["working", "blocked"] {
            view.update(cx, |this, cx| {
                let core = this.terminal.core.as_ref();
                let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
                let list = serde_json::from_value(json!([{
                    "address": "t2", "state": "live", "labels": {"herdr.mute": label},
                    "status": {"app": "claude", "state": state, "title": "agent t2"},
                }]))
                .unwrap_or_else(|e| panic!("list: {e}"));
                let list: Vec<sheprd_core_client::wire::Terminal> = list;
                mailbox.publish(mailbox.note_now(&list));
                this.note_inbox_update();
                this.poll_inbox(cx);
            });
            cx.run_until_parked();
        }
        told.push(cx.debug_bounds(FIRST).is_some());
        assert_eq!(rows(&view, cx), ["Needs you: agent t2"]);
        end_herdr2(&view, cx, &root);
    }
    assert_eq!(told, [false, true]);
}

/// The delay holds for the banner too, on both Herdrs: it comes when the
/// agent still waits, and never for one that went on by itself.
#[gpui::test]
fn issue_999_a_banner_waits_for_the_delay(cx: &mut TestAppContext) {
    for answered in [true, false] {
        let (view, cx) = window(cx, 1200.);
        route(&view, cx, Route::Toast);
        view.update(cx, |this, _| this.notifications.policy.blocked_delay = 30);
        let say = |cx: &mut VisualTestContext, status, seq| {
            says(&view, cx, "a", &[agent("w1:p1", "One", status, seq)]);
        };
        let wait = |cx: &mut VisualTestContext, seconds| {
            cx.executor().advance_clock(Duration::from_secs(seconds));
            tick(&view, cx);
            cx.debug_bounds(FIRST).is_some()
        };
        say(cx, AgentStatus::Working, 1);
        say(cx, AgentStatus::Blocked, 2);
        assert!(!wait(cx, 20), "it is held");
        if answered {
            say(cx, AgentStatus::Working, 3);
        }
        assert_eq!(wait(cx, 11), !answered);
        assert!(!wait(cx, 30), "told once, for five seconds");
    }
}

/// The same for what goes to the system.
#[gpui::test]
fn issue_999_the_system_is_told_after_the_delay(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-delay");
    route(&view, cx, Route::System);
    view.update(cx, |this, _| this.notifications.policy.blocked_delay = 30);
    let mut told = Vec::new();
    for last in ["working", "blocked"] {
        for next in ["working", "blocked", last] {
            state(&view, cx, next);
        }
        told.push(sent(&view, cx).len());
        cx.executor().advance_clock(Duration::from_secs(31));
        tick(&view, cx);
        told.push(sent(&view, cx).len());
    }
    end_herdr2(&view, cx, &root);
    assert_eq!(told, [0, 0, 0, 1]);
}

/// More news than fits is counted, not lost.
#[gpui::test]
fn issue_552_banners_that_do_not_fit_are_counted(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    route(&view, cx, Route::Toast);
    let panes = ["w1:p1", "w1:p2", "w1:p3", "w1:p4", "w1:p5"];
    let all = |status, seq| panes.map(|pane| agent(pane, pane, status, seq));
    says(&view, cx, "a", &all(AgentStatus::Working, 1));
    says(&view, cx, "a", &all(AgentStatus::Done, 2));
    let drawn = [FIRST, "inbox-banner-1", "inbox-banner-2", "inbox-banner-3"];
    assert_eq!(painted(cx, &drawn).len(), 3);
    assert!(cx.debug_bounds("inbox-banner-more").is_some());
    // Two were read elsewhere: the rest fits.
    let mut some = all(AgentStatus::Done, 2);
    some[0].status = AgentStatus::Idle;
    some[1].status = AgentStatus::Idle;
    says(&view, cx, "a", &some);
    assert_eq!(painted(cx, &drawn).len(), 3);
    assert_eq!(cx.debug_bounds("inbox-banner-more"), None);
}

/// Records what the app icon is given.
fn badge(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Rc<RefCell<Vec<usize>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let record = seen.clone();
    view.update(cx, |this, _| {
        this.notifications.policy.badge = true;
        this.notifications
            .badge
            .record(move |count| record.borrow_mut().push(count));
    });
    seen
}

/// The app icon counts the agents that need the person or finished unseen,
/// of every host, and is set only when the number changes.
#[gpui::test]
fn issue_397_the_app_icon_counts_waiting_agents(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let seen = badge(&view, cx);
    let poll = |cx: &mut VisualTestContext| view.update(cx, |this, _| this.poll_badge());
    let first = |status, seq| {
        [
            agent("w1:p1", "One", status, seq),
            agent("w1:p2", "Two", AgentStatus::Working, 1),
        ]
    };
    says(&view, cx, "a", &first(AgentStatus::Blocked, 1));
    says(
        &view,
        cx,
        "b",
        &[
            agent("w1:p1", "Three", AgentStatus::Done, 1),
            agent("w1:p2", "Four", AgentStatus::Idle, 1),
        ],
    );
    poll(cx);
    poll(cx);
    assert_eq!(*seen.borrow(), [2]);
    // In the background the hosts go away; the number stays for the person.
    view.update(cx, |this, _| {
        this.notification_lifecycle(gpui::AppLifecyclePhase::Background);
        for host in ["a", "b"] {
            if let Some(terminal) = this.board.hidden.get_mut(host) {
                terminal.live.connected = false;
            }
        }
        this.note_inbox_update();
    });
    tick(&view, cx);
    poll(cx);
    assert_eq!(*seen.borrow(), [2]);
    view.update(cx, |this, _| this.notifications.active = true);
    says(
        &view,
        cx,
        "b",
        &[agent("w1:p1", "Three", AgentStatus::Idle, 2)],
    );
    says(&view, cx, "a", &first(AgentStatus::Idle, 2));
    poll(cx);
    assert_eq!(*seen.borrow(), [2, 0]);
}

/// The number follows each answer; with the setting off the icon is cleared
/// once and then left alone.
#[gpui::test]
fn issue_1026_the_badge_follows_the_agents_and_its_setting(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 1200.);
    let seen = badge(&view, cx);
    let mut say = |host: &str, status, seq| {
        says(&view, cx, host, &[agent("w1:p1", "One", status, seq)]);
        view.update(cx, |this, _| this.poll_badge());
    };
    say("a", AgentStatus::Blocked, 1);
    say("b", AgentStatus::Blocked, 1);
    say("a", AgentStatus::Working, 2);
    assert_eq!(*seen.borrow(), [1, 2, 1]);
    view.update(cx, |this, _| {
        this.notifications.policy.badge = false;
        this.poll_badge();
        this.poll_badge();
    });
    assert_eq!(*seen.borrow(), [1, 2, 1, 0]);
    let off = view.read_with(cx, |this, _| this.notifications.policy.clone());
    assert_eq!(off, Policy::default(), "the badge is off by default");
}

/// A terminal that only shows an agent of another one is not a second one.
#[gpui::test]
fn issue_397_a_viewer_is_not_counted(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-badge");
    let seen = badge(&view, cx);
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
        let status = json!({"app": "claude", "state": "blocked", "title": "agent t2"});
        let list = serde_json::from_value(json!([
            {"address": "t2", "state": "live", "status": status},
            {"address": "t1", "state": "live", "status": status,
             "foreground": {"pid": 9, "name": "hc", "argv": ["hc", "attach", "t2"]}},
        ]))
        .unwrap_or_else(|e| panic!("list: {e}"));
        let list: Vec<sheprd_core_client::wire::Terminal> = list;
        mailbox.publish(mailbox.note_now(&list));
        this.note_inbox_update();
        this.poll_inbox(cx);
        this.poll_badge();
    });
    let seen = seen.borrow().clone();
    end_herdr2(&view, cx, &root);
    assert_eq!(seen, [1]);
}

/// Herdr 2: an agent that starts to wait is told once, and a tap opens it.
#[gpui::test]
fn issue_306_a_herdr2_agent_that_waits_is_told_once(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-needs-input");
    route(&view, cx, Route::Toast);
    state(&view, cx, "working");
    assert_eq!(cx.debug_bounds(FIRST), None, "the first list is no news");
    let ask = json!({"app": "claude", "state": "blocked", "kind": "permission", "title": "x"});
    report(&view, cx, ask.clone());
    assert!(cx.debug_bounds(FIRST).is_some());
    cx.executor().advance_clock(Duration::from_secs(6));
    report(&view, cx, ask);
    let again = cx.debug_bounds(FIRST).is_some();
    state(&view, cx, "working");
    state(&view, cx, "blocked");
    tap(cx, FIRST);
    wait_for(&view, cx, "t2 in front", |this| {
        focused(this).as_deref() == Some("t2")
    });
    end_herdr2(&view, cx, &root);
    assert!(!again, "the same question again is no news");
}

/// Herdr 2's news reaches the system, each once and without host text, and
/// Settings can send a test.
#[gpui::test]
fn issue_120_herdr2_news_reaches_the_system(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-system");
    route(&view, cx, Route::System);
    state(&view, cx, "working");
    state(&view, cx, "blocked");
    state(&view, cx, "blocked");
    let first = sent(&view, cx);
    let target = view.read_with(cx, |this, _| {
        let posted = this.shell.inbox.banners.posted_to();
        (posted, this.notifications.sent.last().cloned())
    });
    state(&view, cx, "working");
    state(&view, cx, "done");
    let second = sent(&view, cx);
    view.update(cx, |this, _| this.notifications.send_test());
    let last = sent(&view, cx).pop();
    end_herdr2(&view, cx, &root);
    assert_eq!(first, ["Agent needs attention"]);
    let (posted, sent) = target;
    let (tag, pane) = posted.unwrap_or_else(|| panic!("nothing to open"));
    assert_eq!(sent.map(|(tag, _)| tag), Some(tag));
    assert_eq!(pane, "yebisu\0t2");
    assert_eq!(second, ["Agent needs attention", "Agent finished"]);
    assert_eq!(last.as_deref(), Some("Test notification"));
}

/// The end of a long command is told when the person wants that and does not
/// watch the terminal, never in the settings a new iPad has.
#[gpui::test]
fn issue_749_the_end_of_a_long_command_is_told(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-command");
    route(&view, cx, Route::Toast);
    let mut told = Vec::new();
    for (wanted, address) in [(false, "t2"), (true, "t1"), (true, "t2")] {
        view.update(cx, |this, cx| {
            this.notifications.policy.commands = wanted;
            let core = this.terminal.core.as_ref();
            let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
            mailbox.publish_command(address, "cargo\u{1b}");
            this.note_inbox_update();
            this.poll_inbox(cx);
        });
        cx.run_until_parked();
        told.push(cx.debug_bounds(FIRST).is_some());
    }
    tap(cx, FIRST);
    wait_for(&view, cx, "t2 in front", |this| {
        focused(this).as_deref() == Some("t2")
    });
    end_herdr2(&view, cx, &root);
    assert_eq!(told, [false, false, true], "t1 is in front");
}

/// The rows the menus and marks are read from are the drawn ones.
#[gpui::test]
fn issue_1601_a_herdr2_row_offers_mute(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-mute-menu");
    route(&view, cx, Route::Toast);
    tick(&view, cx);
    send(cx, H2_ROW, Input::Secondary);
    tap(cx, MUTE);
    state(&view, cx, "blocked");
    let told = cx.debug_bounds(FIRST).is_some();
    let rows = rows(&view, cx);
    end_herdr2(&view, cx, &root);
    assert_eq!(
        (told, rows),
        (false, vec!["Needs you: agent t2".to_owned()])
    );
}

/// A tap on Herdr 2 news before its host is back after the background waits
/// for it (review 14508582021), unless the person goes on by hand.
#[gpui::test]
fn a_tapped_herdr2_notification_waits_for_its_host(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = herdr2(cx, "inbox-tapped");
    route(&view, cx, Route::System);
    for (goes_on, opened) in [(true, "t1"), (false, "t2")] {
        state(&view, cx, "working");
        state(&view, cx, "blocked");
        view.update(cx, |this, cx| {
            let posted = this.shell.inbox.banners.posted_to();
            let (tag, _) = posted.unwrap_or_else(|| panic!("nothing to open"));
            // The host is not listed yet.
            this.shell.inbox.live.clear();
            this.notifications.set_status("");
            assert!(this.open_posted_banner(&tag, cx));
            assert_eq!(this.notifications.status, "", "no refusal");
            if goes_on {
                this.note_person();
            }
        });
        state(&view, cx, "blocked");
        // Long enough for a tap that was not dropped to have moved it.
        let since = Instant::now();
        wait_for(&view, cx, "the agent in front", |this| {
            let there = focused(this).as_deref() == Some(opened);
            assert!(there || !goes_on, "the person went on");
            there && (!goes_on || since.elapsed() > Duration::from_millis(400))
        });
    }
    end_herdr2(&view, cx, &root);
}
