//! The offer in the … menu, and what a tap on it types (issues 288 and 1568).
use crate::{
    app::Smoke,
    core::resume::{Agent, Offer, Place},
    core_mock::{Host, paste::Probe},
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::herdr2_hosts,
        shared_doc_rig::{Shared, block, redraw, tab},
        sidebar::AgentIdentity,
        sidebar_status::SidebarStatus,
    },
};
use gpui::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchPhase,
    VisualTestContext, point, px, size,
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "resume_offer/line_tests.rs"]
mod line;

const ROW: &str = "shell-overflow-item-Resume claude";

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            this.refresh_terminal_input();
            ready(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "the core did not become ready");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn open_menu(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.run_until_parked();
}

/// The offer comes and goes, so its row is the menu's last: a finger pulls
/// the menu up to it.
fn to_the_end(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let menu = cx.debug_bounds("shell-overflow-menu");
    cx.simulate_event(ScrollEvent {
        position: menu.unwrap_or_else(|| panic!("no menu")).center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Touch,
    });
    for _ in 0..2 {
        open_menu(view, cx);
    }
}

fn window(cx: &mut TestAppContext) -> (Entity<Smoke>, Host, Probe, &mut VisualTestContext) {
    let (probe, host) = (Probe::default(), Host::default());
    let peer = host.with_paste(false, probe.clone());
    let (backend, _receipts) = peer.unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.setup_input.text = "resume-offer".into();
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, |this| {
        this.terminal.live.connected && this.terminal.input.ready
    });
    (view, host, probe, cx)
}

/// Everything the core's terminals were sent.
fn typed(probe: &Probe) -> String {
    let bytes = probe
        .lock()
        .inputs
        .iter()
        .flat_map(|(_, bytes)| bytes.clone())
        .collect();
    String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}"))
}

fn commit(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    view.update(cx, |this, _| {
        let input = this.terminal.input.commit(text);
        this.send_terminal(input.unwrap_or_else(|| panic!("typing refused")));
    });
}

#[gpui::test]
fn issue_288_a_tap_that_would_reach_something_else_types_nothing(cx: &mut TestAppContext) {
    let (view, host, probe, cx) = window(cx);
    let pane = view.update(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.resume_offers().publish(&pane, Agent::Claude);
        pane
    });
    let accept = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            this.accept_resume_offer();
            assert!(
                this.resume_offer().is_some(),
                "a refused tap spent the offer"
            );
            this.terminal.live.status.clone()
        })
    };
    // The row was drawn for another pane.
    open_menu(&view, cx);
    view.update(cx, |this, _| {
        assert_eq!(this.shell.resume_offer.row, Some(pane.clone()));
        this.shell.resume_offer.row = Some("elsewhere".into());
    });
    assert_eq!(accept(&view, cx), "Not resumed: another pane has the focus");
    open_menu(&view, cx);
    // Half a command waits on the line: Return would run both as one.
    commit(&view, cx, "rm -rf ./");
    wait(&view, cx, |_| typed(&probe).ends_with("./"));
    let half = "Not resumed: clear the terminal's line first";
    assert_eq!(accept(&view, cx), half);
    commit(&view, cx, "\r");
    view.update(cx, |this, _| {
        let at = this.terminal.input.destination.clone();
        let at = at.unwrap_or_else(|| panic!("no destination"));
        this.shell.resume_offer.begun(&at);
    });
    assert_eq!(accept(&view, cx), half, "a paste is on the line too");
    commit(&view, cx, "\r");
    view.update(cx, |this, _| {
        this.terminal.input.hold_until_tap("Rename closed")
    });
    assert_eq!(accept(&view, cx), "Not resumed: tap the terminal first");
    view.update(cx, |this, _| this.terminal.input.fresh_gesture());
    wait(&view, cx, |_| typed(&probe).ends_with("\r\r"));
    assert_eq!(typed(&probe), "rm -rf ./\r\r");
    // The peer only echoes: this is the shell's answer to the Returns.
    line::prints((&view, &host, &pane), cx, "\r\n$ ", "$ ");
    // Nothing is in the way now.
    view.update(cx, |this, _| {
        this.accept_resume_offer();
        this.accept_resume_offer();
    });
    wait(&view, cx, |_| typed(&probe).ends_with("continue\r"));
    assert_eq!(typed(&probe), "rm -rf ./\r\rclaude --continue\r");
}

#[gpui::test]
fn issue_288_the_offer_types_the_command_once_and_only_when_tapped(cx: &mut TestAppContext) {
    let (view, _host, probe, cx) = window(cx);
    open_menu(&view, cx);
    assert!(cx.debug_bounds(ROW).is_none(), "no offer, no row");
    let pane = view.update(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.resume_offers().publish(&pane, Agent::Claude);
        core.resume_offers().publish("elsewhere", Agent::Codex);
        pane
    });
    wait(&view, cx, |this| this.terminal.input.ready);
    view.read_with(cx, |this, _| {
        assert_eq!(this.resume_offer(), Some((pane, Agent::Claude.into())));
        assert_eq!(
            this.notifications.visible_status_at(Instant::now()),
            "claude ended when the host restarted · Resume is in the … menu"
        );
    });
    open_menu(&view, cx);
    let row = cx
        .debug_bounds(ROW)
        .unwrap_or_else(|| panic!("no Resume row"));
    assert!(probe.lock().inputs.is_empty(), "typed without a tap");
    cx.simulate_click(row.center(), Modifiers::none());
    wait(&view, cx, |_| typed(&probe).ends_with('\r'));
    assert_eq!(typed(&probe), "claude --continue\r");
    open_menu(&view, cx);
    assert!(cx.debug_bounds(ROW).is_none(), "the offer was not spent");
    view.update(cx, |this, _| this.accept_resume_offer());
    wait(&view, cx, |this| this.terminal.input.ready);
    assert_eq!(typed(&probe), "claude --continue\r", "typed twice");
}

fn focused(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        pane.unwrap_or_else(|| panic!("no pane"))
    })
}

fn publish(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: &str, offer: Offer) {
    view.read_with(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.resume_offers().publish(pane, offer);
    });
}

/// The line under the row is what a tap types: when another agent ended in
/// the pane meanwhile, the menu has to show its line first.
#[gpui::test]
fn issue_1568_only_the_line_that_was_shown_is_typed(cx: &mut TestAppContext) {
    let (view, host, probe, cx) = window(cx);
    let pane = focused(&view, cx);
    line::prints((&view, &host, &pane), cx, "\r\n$ ", "$ ");
    publish(&view, cx, &pane, Agent::Claude.into());
    open_menu(&view, cx);
    let line = cx.debug_bounds("resume-command");
    assert!(line.is_some(), "what the tap types is shown first");
    publish(&view, cx, &pane, Agent::Codex.into());
    view.update(cx, |this, _| this.accept_resume_offer());
    let status = view.read_with(cx, |this, _| this.terminal.live.status.clone());
    assert_eq!(status, "Not resumed: open the menu again");
    assert_eq!(typed(&probe), "");
    open_menu(&view, cx);
    view.update(cx, |this, _| this.accept_resume_offer());
    wait(&view, cx, |_| typed(&probe).ends_with('\r'));
    assert_eq!(typed(&probe), "codex resume --last\r");
}

/// An agent yebisu cannot start again is named, and nothing offers to type.
#[gpui::test]
fn issue_1568_an_agent_without_a_command_is_only_named(cx: &mut TestAppContext) {
    let (view, _host, probe, cx) = window(cx);
    let pane = focused(&view, cx);
    let goose = Offer {
        app: "goose".into(),
        folder: "/w/app".into(),
    };
    publish(&view, cx, &pane, goose.clone());
    wait(&view, cx, |this| {
        this.notifications.visible_status_at(Instant::now())
            == "goose ended when the host restarted · it ran in /w/app"
    });
    open_menu(&view, cx);
    assert!(cx.debug_bounds("resume-command").is_none());
    view.update(cx, |this, _| this.accept_resume_offer());
    assert_eq!(typed(&probe), "");
    // AGENTS names it too, and does not say that it can be resumed.
    let pane = list(&view, cx, 200, ("zsh", "/w/app"), None);
    publish(&view, cx, &pane, goose);
    let title = "goose ended when the host restarted".to_owned();
    view.read_with(cx, |this, _| {
        assert_eq!(agents(this), [(pane, title, SidebarStatus::Unknown)]);
    });
}

/// From the host's lists to the terminal: one tap types the command into that
/// terminal once.
#[gpui::test]
fn issue_1568_a_tap_types_the_agents_command_once(cx: &mut TestAppContext) {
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
    let note = |cx: &mut VisualTestContext, list: Value| {
        let list: Vec<sheprd_core_client::wire::Terminal> =
            serde_json::from_value(list).unwrap_or_else(|e| panic!("list: {e}"));
        shared.view.update(cx, |this, cx| {
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("core"));
            core.statuses_mailbox().publish_list(&list);
            cx.notify();
        });
        redraw(cx);
    };
    // It is kept in the iPad's file for the next connection. A list that
    // comes while the file's store is in use leaves that to the next one.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !shared.saved().contains("claude") {
        assert!(Instant::now() < deadline, "the agent was never kept");
        let runs = json!({"status": {"app": "claude", "state": "idle"}});
        note(cx, list(1, runs));
        std::thread::sleep(Duration::from_millis(5));
    }
    open_menu(&shared.view, cx);
    assert!(cx.debug_bounds(ROW).is_none(), "the agent runs");
    note(cx, list(2, json!({"reason": "stopped_by_restart"})));
    line::prints(
        (&shared.view, &shared.host, "t1"),
        cx,
        "\x1b[2J\x1b[H$ ",
        "$ ",
    );
    note(cx, list(2, json!({"reason": "stopped_by_restart"})));
    open_menu(&shared.view, cx);
    assert!(
        cx.debug_bounds("resume-command").is_some(),
        "what the tap types is shown first"
    );
    // While the window changes the terminal's size, or its newest frame is not
    // the drawn one, the tap types nothing, says so and keeps the offer: the
    // person taps again.
    let deadline = Instant::now() + Duration::from_secs(20);
    let at = loop {
        shared.until(cx, "the terminal", |this| this.terminal.input.ready);
        open_menu(&shared.view, cx);
        to_the_end(&shared.view, cx);
        let row = cx.debug_bounds(ROW);
        let at = row.unwrap_or_else(|| panic!("no Resume row")).center();
        cx.simulate_click(at, Modifiers::none());
        let (kept, said) = shared.view.read_with(cx, |this, _| {
            let core = this.terminal.core.as_ref();
            let core = core.unwrap_or_else(|| panic!("core"));
            let kept = core.resume_offers().get("t1").is_some();
            (kept, this.terminal.live.status.clone())
        });
        if !kept {
            break at;
        }
        assert!(Instant::now() < deadline, "refused again and again: {said}");
    };
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    let text = |this: &Smoke| {
        let surface = this.terminal.live.surface.clone();
        let cells = surface.iter().flat_map(|surface| &surface.frame.cells);
        cells.map(|cell| cell.symbol.as_str()).collect::<String>()
    };
    // The mock echoes what a terminal reads.
    shared.until(cx, "the command", |this| {
        text(this).contains("claude --continue")
    });
    std::thread::sleep(Duration::from_millis(200));
    shared.until(cx, "the rest", |_| true);
    let shown = shared.view.read_with(cx, |this, _| text(this));
    assert_eq!(shown.matches("claude --continue").count(), 1);
    open_menu(&shared.view, cx);
    assert!(cx.debug_bounds(ROW).is_none());
}

/// The Herdr 2 rows of AGENTS: pane, shown name, status.
fn agents(this: &Smoke) -> Vec<(String, String, SidebarStatus)> {
    let hosts = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden_core);
    let lines = hosts.iter().flat_map(|host| &host.agents);
    lines
        .map(|line| {
            let pane = line.row.identity.pane.clone();
            (pane, line.shown.clone(), line.row.status)
        })
        .collect()
}

/// One list of the core: the focused pane, what runs in it and its status.
fn list(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    pid: i32,
    (program, cwd): (&str, &str),
    status: Option<&str>,
) -> String {
    view.update(cx, |this, _| {
        let snapshot = this.terminal.live.snapshot.as_ref();
        let pane = snapshot.and_then(|snapshot| snapshot.focused_pane_id.clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let terminal = serde_json::from_value(serde_json::json!({
            "address": &pane, "state": "live", "keep": true, "pid": pid,
            "foreground": {"argv": [program], "name": program, "pid": pid + 1, "cwd": cwd},
            "status": status.map(|state| serde_json::json!({
                "app": "claude-code", "state": state, "title": "Fix login",
            })),
        }))
        .unwrap_or_else(|e| panic!("terminal: {e}"));
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.statuses_mailbox().publish_list(&[terminal]);
        pane
    })
}

#[gpui::test]
fn issue_99_an_ended_agent_keeps_its_row_and_starts_once_in_its_folder(cx: &mut TestAppContext) {
    let (view, _host, probe, cx) = window(cx);
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no session"));
        core.statuses_mailbox().watch_agents(Place {
            root: None,
            host: "resume-offer".into(),
            session: "default".into(),
            core: "core".into(),
            stop: Arc::default(),
        });
    });
    let (before, after) = (100, 200);
    let pane = list(&view, cx, before, ("claude", "/w"), Some("working"));
    view.read_with(cx, |this, _| {
        assert_eq!(agents(this).len(), 1);
    });
    let inbox = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.note_inbox_update();
            this.poll_inbox(cx);
            let kind = HerdrKind::Herdr2;
            let host = "resume-offer".to_owned();
            let pane = pane.clone();
            let row = this.inbox_row(&AgentIdentity { host, kind, pane });
            row.is_some()
        })
    };
    assert!(inbox(&view, cx), "the inbox has the working agent");
    view.read_with(cx, |this, _| {
        assert_eq!(agents(this)[0].2, SidebarStatus::Working);
    });
    // The host restarted: a bare shell, no status, and in another folder.
    list(&view, cx, after, ("zsh", "/home"), None);
    let ended = "claude ended, open to resume".to_owned();
    view.read_with(cx, |this, _| {
        let row = (pane.clone(), ended, SidebarStatus::Unknown);
        assert_eq!(agents(this), [row], "the agent left AGENTS");
    });
    assert!(!inbox(&view, cx), "an ended agent is no finished one");
    // The window may still be changing the terminal's size.
    wait(&view, cx, |this| this.terminal.input.ready);
    view.update(cx, |this, _| {
        assert_eq!(
            this.resume_row(),
            Some((Agent::Claude.label(), Agent::Claude.command()))
        );
        this.accept_resume_offer();
        assert_eq!(
            this.terminal.live.status,
            "Not resumed: go to its folder first · /w"
        );
    });
    assert!(probe.lock().inputs.is_empty(), "typed in the wrong folder");
    list(&view, cx, after, ("zsh", "/w"), None);
    view.update(cx, |this, _| {
        this.accept_resume_offer();
        this.accept_resume_offer();
        assert!(agents(this).is_empty(), "the row outlived its offer");
    });
    wait(&view, cx, |_| typed(&probe).ends_with('\r'));
    list(&view, cx, after, ("claude", "/w"), Some("working"));
    view.update(cx, |this, _| {
        assert_eq!(agents(this)[0].2, SidebarStatus::Working);
        this.accept_resume_offer();
    });
    wait(&view, cx, |this| this.terminal.input.ready);
    assert_eq!(typed(&probe), "claude --continue\r");
}
