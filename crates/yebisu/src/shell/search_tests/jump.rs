//! Jump to any terminal: plain shells too, on both Herdrs, by whatever they
//! are known by; and the pull that opens the panel.
use super::*;
use crate::{
    core::{
        Command, Session,
        status::{PollPlan, StatusSource},
    },
    core_mock::Host,
    settings::SettingsHost,
    shell::{
        search::{DismissReason, Restored, SearchItem, UNAVAILABLE, terminals::TERMINALS},
        single_pane::Mailbox,
    },
};
use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase};
use serde_json::json;
use std::sync::Arc;

type Wire = Receiver<(u32, Vec<u8>)>;

/// The rows of TERMINALS.
fn terminals(fake: &RecordedSearch) -> Vec<SearchItem> {
    fake.shown()
        .1
        .sections
        .into_iter()
        .filter(|section| section.title == TERMINALS)
        .flat_map(|section| section.items)
        .collect()
}

fn query(fake: &RecordedSearch, cx: &mut VisualTestContext, text: &str) {
    push(fake, cx, SearchEvent::QueryChanged(text.into()));
}

fn select(fake: &RecordedSearch, cx: &mut VisualTestContext, id: u64) {
    let (revision, _) = fake.shown();
    push(fake, cx, SearchEvent::Selected { id, revision });
}

/// A view on the Herdr 2 `host`, whose terminals are listed as the
/// application lists them.
fn herdr2<'a>(
    cx: &'a mut TestAppContext,
    host: &Host,
) -> (Entity<Smoke>, Wire, &'a mut VisualTestContext) {
    let (backend, wire) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("mock core: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    view.update(cx, |this, _| {
        this.select_host("pro-dev");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = crate::live::Live::default();
        this.terminal.open = true;
        let session = Session::start_with(
            "pro-dev".into(),
            generation,
            this.terminal.link.inbox.clone(),
            move || Ok(backend),
            None,
            Mailbox::detached(),
            PollPlan {
                source: StatusSource::Core,
                period: Duration::from_millis(20),
            },
        );
        this.terminal.core = Some(session.unwrap_or_else(|e| panic!("session: {e}")));
    });
    wait(&view, cx, "the Herdr 2 session", |this| {
        this.terminal.live.connected
            && this
                .terminal
                .core
                .as_ref()
                .is_some_and(|core| core.facts().values().any(|facts| !facts.is_empty()))
    });
    (view, wire, cx)
}

fn focused(this: &Smoke) -> Option<&str> {
    crate::board::snapshot(&this.terminal.live)?
        .focused_pane_id
        .as_deref()
}

/// A Herdr 1 pane that runs no agent is found and opened; the daemon gets
/// one focus request for it.
#[gpui::test]
fn a_plain_herdr1_shell_is_found_and_opened(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    let shell = |live: &mut crate::live::Live| {
        for snapshot in [&mut live.snapshot, &mut live.pending_snapshot]
            .into_iter()
            .flatten()
        {
            let snapshot = Arc::make_mut(snapshot);
            snapshot.agents.retain(|agent| agent.pane_id != "w2:p2");
            for pane in &mut snapshot.panes {
                if pane.pane_id == "w2:p2" {
                    pane.label = None;
                    pane.cwd = Some("/Users/sh1/src/billing".into());
                    pane.foreground_cwd = None;
                }
            }
        }
    };
    view.update(cx, |this, _| {
        shell(&mut this.terminal.live);
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            shell(&mut live);
        }
    });
    let fake = install_fake(&view, cx);
    opened(&view, &fake, cx);
    query(&fake, cx, "billing");
    let found = terminals(&fake);
    assert_eq!(found.len(), 1, "{:?}", fake.shown());
    assert!(found[0].detail.contains("A"), "{:?}", found[0]);
    select(&fake, cx, found[0].id);
    assert_eq!(fake.0.borrow().dismissed, [found[0].id]);
    let sent = requests(&receipts);
    assert_eq!(
        sent.iter()
            .filter(|request| request.contains("w2:p2"))
            .count(),
        1,
        "{sent:?}"
    );
}

/// Herdr 2: found by title, name, folder and address, then opened. A row
/// drawn before a reconnect is refused.
#[gpui::test]
fn a_plain_herdr2_shell_is_found_by_anything_and_opened(cx: &mut TestAppContext) {
    let host = Host::default();
    host.viewers().describe(
        "t2",
        json!({"title": "finalize #1234", "name": "wt-pr-3754", "cwd": "/src/billing"}),
    );
    let (view, _wire, cx) = herdr2(cx, &host);
    let fake = install_fake(&view, cx);
    opened(&view, &fake, cx);
    assert!(terminals(&fake).len() >= 2, "every shell is listed");
    for text in ["1234", "3754", "src billing", "t2", "ＦＩＮＡＬ"] {
        query(&fake, cx, text);
        let found = terminals(&fake);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert_eq!(found[0].title, "wt-pr-3754");
        assert!(found[0].detail.contains("/src/billing"));
    }
    let row = terminals(&fake)[0].id;
    view.update(cx, |this, _| this.terminal.link.generation += 1);
    select(&fake, cx, row);
    assert!(fake.0.borrow().dismissed.is_empty(), "a stale row opened");
    assert_eq!(fake.shown().1.message.as_deref(), Some(UNAVAILABLE));
    view.update(cx, |this, _| this.terminal.link.generation -= 1);
    query(&fake, cx, "1234");
    let row = terminals(&fake)[0].id;
    select(&fake, cx, row);
    assert_eq!(fake.0.borrow().dismissed, [row]);
    close(&fake, cx, DismissReason::Selected(row), Restored::Text);
    wait(&view, cx, "t2 opened", |this| focused(this) == Some("t2"));

    // What was opened last is listed first.
    view.update(cx, |this, cx| this.poll_pane_map(cx));
    opened(&view, &fake, cx);
    query(&fake, cx, "");
    assert_eq!(terminals(&fake)[0].title, "wt-pr-3754");
}

/// An agent has its row under AGENTS and no second one under TERMINALS.
#[gpui::test]
fn an_agent_is_listed_once(cx: &mut TestAppContext) {
    let host = Host::default();
    host.viewers().describe(
        "t2",
        json!({"status": {"app": "claude", "state": "working", "title": "Merge PR 12"}}),
    );
    let (view, _wire, cx) = herdr2(cx, &host);
    wait(&view, cx, "the agent's row", |this| {
        !this.sidebar_rows("").agents.is_empty()
    });
    let fake = install_fake(&view, cx);
    opened(&view, &fake, cx);
    for text in ["", "merge", "t2"] {
        query(&fake, cx, text);
        let rows = fake.shown().1.sections.into_iter().flat_map(|s| s.items);
        let found = rows.filter(|row| row.title.contains("Merge PR 12"));
        assert_eq!(found.count(), 1, "{text:?}: {:?}", fake.shown());
    }
}

/// A helper without a status says who started it.
#[gpui::test]
fn a_helper_shell_names_the_terminal_that_started_it(cx: &mut TestAppContext) {
    let host = Host::default();
    host.viewers().describe("t1", json!({"name": "builder"}));
    host.viewers()
        .describe("t2", json!({"name": "tests", "parent": "t1"}));
    let (view, _wire, cx) = herdr2(cx, &host);
    let fake = install_fake(&view, cx);
    opened(&view, &fake, cx);
    query(&fake, cx, "tests");
    let found = terminals(&fake);
    assert_eq!(found[0].title, "↳ tests");
    assert!(found[0].detail.starts_with("from builder"), "{found:?}");
}

/// Choosing an agent that is the second pane of a split in another tab puts
/// the keyboard in that pane, not in the one the tab had last.
#[gpui::test]
fn issue_898_a_chosen_agent_in_a_split_gets_the_keyboard(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, wire, cx) = herdr2(cx, &host);
    let run = |view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command| {
        view.update(cx, |this, _| {
            this.try_core_command(command)
                .unwrap_or_else(|e| panic!("command: {e}"));
        });
    };
    // Tab A holds t1; tab B holds t2 and, beside it, the split's new t3.
    let first = view
        .read_with(cx, |this, _| focused(this).map(str::to_owned))
        .unwrap_or_else(|| panic!("a first pane"));
    let other = if first == "t1" { "t2" } else { "t1" };
    run(&view, cx, Command::FocusAddress(other.into()));
    wait(&view, cx, "tab B", |this| focused(this) == Some(other));
    run(&view, cx, Command::Split);
    wait(&view, cx, "the split", |this| {
        focused(this).is_some_and(|pane| pane != other)
    });
    let agent = view
        .read_with(cx, |this, _| focused(this).map(str::to_owned))
        .unwrap_or_else(|| panic!("the new pane"));
    host.viewers().describe(
        &agent,
        json!({"status": {"app": "claude", "state": "working", "title": "Merge PR 12"}}),
    );
    run(&view, cx, Command::FocusAddress(other.into()));
    wait(&view, cx, "the shell again", |this| {
        focused(this) == Some(other)
    });
    run(&view, cx, Command::FocusAddress(first.clone()));
    wait(&view, cx, "tab A", |this| {
        focused(this) == Some(first.as_str())
    });
    wait(&view, cx, "the agent's row", |this| {
        !this.sidebar_rows("").agents.is_empty()
    });

    let fake = install_fake(&view, cx);
    opened(&view, &fake, cx);
    query(&fake, cx, "merge");
    let (_, id) = row_id(&fake, "Merge PR 12");
    select(&fake, cx, id);
    close(&fake, cx, DismissReason::Selected(id), Restored::Text);
    wait(&view, cx, "the agent's pane", |this| {
        this.refresh_terminal_input();
        focused(this) == Some(agent.as_str()) && this.terminal.input.ready
    });
    while wire.try_recv().is_ok() {}
    type_text(&view, cx, "x");
    let mut typed = None;
    wait(&view, cx, "the key", |_| {
        typed = typed.take().or_else(|| wire.try_recv().ok());
        typed.is_some()
    });
    let Some((channel, bytes)) = typed else {
        panic!("the key");
    };
    assert_eq!(bytes, b"x");
    let to = host
        .viewers()
        .attaches()
        .into_iter()
        .rev()
        .find(|attached| attached.channel == channel)
        .map(|attached| attached.terminal);
    assert_eq!(to.as_deref(), Some(agent.as_str()));
    assert!(wire.recv_timeout(Duration::from_millis(100)).is_err());
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(5),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
}

/// One finger from the top of the list `travel` points down, then up.
fn pull(cx: &mut VisualTestContext, travel: f32) {
    let list = cx
        .debug_bounds("shell-sidebar-list")
        .unwrap_or_else(|| panic!("the sidebar's list"));
    let start = point(list.center().x, list.top() + px(60.));
    finger(cx, TouchPhase::Started, start);
    for step in 1..=8 {
        let at = point(start.x, start.y + px(travel * step as f32 / 8.));
        finger(cx, TouchPhase::Moved, at);
        cx.executor().advance_clock(Duration::from_millis(16));
    }
    // It rests before it lifts, so the list does not coast.
    cx.executor().advance_clock(Duration::from_millis(400));
    finger(cx, TouchPhase::Ended, point(start.x, start.y + px(travel)));
    cx.run_until_parked();
}

#[gpui::test]
fn pulling_the_list_down_opens_search(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    let fake = install_fake(&view, cx);
    pull(cx, 30.);
    assert_eq!(fake.presents(), 0, "a short pull opens nothing");
    pull(cx, -120.);
    assert_eq!(fake.presents(), 0, "scrolling the list opens nothing");
    pull(cx, 140.);
    assert_eq!(fake.presents(), 1, "a pull opens search once");
    assert_eq!(phase(&view, cx), Some(Phase::Presenting));
}

/// Halfway down the list the same movement only scrolls it back.
#[gpui::test]
fn pulling_a_list_that_is_scrolled_down_opens_nothing(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    cx.simulate_resize(size(px(1200.), px(420.)));
    cx.run_until_parked();
    let fake = install_fake(&view, cx);
    pull(cx, -110.);
    let offset = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.rename.sidebar_scroll.offset().y)
    };
    let end = view.read_with(cx, |this, _| this.shell.rename.sidebar_scroll.max_offset());
    assert!(
        offset(cx) < px(-20.),
        "scrolled down: {:?} of {end:?}",
        offset(cx)
    );
    pull(cx, 140.);
    assert_eq!(offset(cx), px(0.), "scrolled back to its top");
    assert_eq!(fake.presents(), 0);
    pull(cx, 140.);
    assert_eq!(fake.presents(), 1, "from its top it is a pull");
}

/// ⌘P opens the same panel from the terminal, and the terminal gets nothing.
#[gpui::test]
fn command_p_opens_search(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    let fake = install_fake(&view, cx);
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-p");
    cx.run_until_parked();
    assert_eq!(fake.presents(), 1);
    assert!(sent(&view, &receipts, cx).is_empty());
}

/// The view of a host that was just selected can have the defaults still. ⌘P
/// is the program's there too, when the settings say so.
#[gpui::test]
fn command_p_reads_the_settings_of_a_host_just_selected(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    let fake = install_fake(&view, cx);
    let root = std::env::temp_dir().join(format!("yebisu-command-p-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut settings = SettingsHost::open(root).unwrap_or_else(|error| panic!("{error}"));
    settings.draft.command_control = true;
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.settings = Some(settings);
            assert!(!this.terminal.input.options.command_control, "synced");
        });
    });
    cx.simulate_keystrokes("cmd-p");
    cx.run_until_parked();
    assert_eq!(fake.presents(), 0);
}
