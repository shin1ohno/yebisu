//! What a core lists beside the statuses, in the rows of AGENTS: programs
//! that report nothing, messages, counts, wrappers and names.
use super::*;
use crate::{
    app::Smoke,
    core::status::StatusMailbox,
    hosts::HostName,
    shell::sidebar::{
        agent_icon::{AgentIcon, INK},
        model::{HostEntry, agents_list},
        tests::agent_menu::{H2_ROW, end_herdr2},
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;

fn terminals(list: Value) -> Vec<Terminal> {
    serde_json::from_value(list).unwrap_or_else(|error| panic!("terminals: {error}"))
}

/// The host's rows after its core listed `list`, as the poll keeps it.
fn lists(state: &SidebarState, list: Value) -> HostEntry {
    let mailbox = StatusMailbox::default();
    let statuses = mailbox.note_now(&terminals(list));
    described_host("pro-dev", &mailbox, &statuses, state)
}

fn runs(address: &str, argv: &[&str], status: Value) -> Value {
    json!({"address": address, "state": "live", "argv": ["zsh"], "status": status,
           "foreground": {"pid": 7, "argv": argv}})
}

/// Name, status and icon of every AGENTS row.
fn rows_of(host: &HostEntry) -> Vec<(String, SidebarStatus, AgentIcon)> {
    agents_list(std::slice::from_ref(host))
        .into_iter()
        .map(|line| (line.shown, line.row.status, line.row.icon))
        .collect()
}

#[test]
fn issue_158_a_silent_claude_is_an_agent_with_an_unknown_state() {
    let state = SidebarState::default();
    let host = lists(
        &state,
        json!([
            runs("t1", &["claude"], Value::Null),
            runs("t2", &["-zsh"], Value::Null),
            runs("t3", &["vim"], Value::Null),
        ]),
    );
    let claude = ("claude".into(), SidebarStatus::Unknown, AgentIcon::Claude);
    assert_eq!(rows_of(&host), [claude]);
    assert!(host.spaces[0].tags().is_empty(), "it asks for nobody");
}

#[test]
fn issue_125_a_silent_copilot_is_listed() {
    let state = SidebarState::default();
    let silent = json!([runs("t1", &["node", "/usr/local/bin/copilot"], Value::Null)]);
    let copilot = (
        "copilot".to_owned(),
        SidebarStatus::Unknown,
        AgentIcon::Copilot,
    );
    assert_eq!(rows_of(&lists(&state, silent)), [copilot]);
    // Its row goes when it ends and the shell is back.
    let ended = json!([runs("t1", &["-zsh"], Value::Null)]);
    assert!(rows_of(&lists(&state, ended)).is_empty());
}

#[test]
fn issue_109_a_windows_claude_started_by_hand_has_its_icon() {
    let state = SidebarState::default();
    let windows = |address: &str, name: &str| {
        json!({"address": address, "state": "live", "status": null,
               "foreground": {"pid": 7, "name": name}})
    };
    let host = lists(
        &state,
        json!([windows("t1", "claude.exe"), windows("t2", "pwsh")]),
    );
    let claude = ("claude".into(), SidebarStatus::Unknown, AgentIcon::Claude);
    assert_eq!(rows_of(&host), [claude]);
}

#[test]
fn issue_538_a_space_with_a_silent_agent_does_not_say_no_agent() {
    let state = SidebarState::default();
    let detail = |list| lists(&state, list).spaces[0].detail.clone();
    let claude = runs("t1", &["/usr/local/bin/claude"], Value::Null);
    let shell = runs("t2", &["-zsh"], Value::Null);
    assert_eq!(detail(json!([claude, shell])), "claude · Unknown");
    assert_eq!(detail(json!([shell])), "No agent");
}

#[test]
fn issue_502_what_the_agent_says_stands_beside_its_status() {
    let state = SidebarState::default();
    let host = HostName::new("pro-dev");
    let line = |msg: &str| {
        let status = json!({"state": "idle", "app": "claude", "msg": msg, "title": "Fix"});
        let entry = lists(&state, json!([runs("t7", &["claude"], status)]));
        entry.agents[0].clone()
    };
    let says = line("validating\nstep 2");
    assert_eq!(says.row.status, SidebarStatus::Idle);
    assert_eq!(
        says.second_line(&host, false),
        "validating step 2 · default · pro-dev"
    );
    assert_eq!(says.second_line(&host, true), "default · pro-dev");
    assert!(says.spoken(&host).ends_with(", validating step 2"));
    assert_eq!(
        line(" ").second_line(&host, false),
        "default · pro-dev",
        "nothing said, nothing shown"
    );
}

#[test]
fn issue_330_a_wrapped_claude_has_its_own_name_and_colour() {
    let state = SidebarState::default();
    let host = HostName::new("pro-dev");
    let shown = |argv: &str, app: &str| {
        let status = json!({"state": "working", "app": app, "title": "Fix"});
        let entry = lists(&state, json!([runs("t1", &[argv], status)]));
        let line = entry.agents[0].clone();
        assert_eq!(line.row.icon, AgentIcon::from_app(Some(app)));
        (line.second_line(&host, false), line.notes.ink())
    };
    let plain = ("default · pro-dev".to_owned(), INK);
    let (second, ink) = shown("claude-xyz", "claude-code");
    assert_eq!(second, "claude-xyz · default · pro-dev");
    assert_ne!(ink, INK);
    for (argv, app) in [
        ("claude", "claude-code"),
        ("claude-code", "claude-code"),
        ("claude-2.1.309", "claude-code"),
        ("codex-aarch64-apple-darwin", "codex"),
        ("claude-xyz", "codex"),
        ("zsh", "claude-code"),
    ] {
        assert_eq!(shown(argv, app), plain, "{argv} as {app}");
    }
}

#[test]
fn issue_2068_an_untitled_helper_is_named_by_its_program() {
    let state = SidebarState::default();
    let helper = runs("t7", &["codex"], json!({"state": "working"}));
    let names = rows_of(&lists(&state, json!([helper])));
    assert_eq!(names[0].0, "codex", "never its address");
}

#[test]
fn issue_918_codebuddy_has_a_name_and_a_mark() {
    let state = SidebarState::default();
    let row = |app: &str| {
        let status = json!({"state": "working", "app": app, "title": ""});
        rows_of(&lists(&state, json!([runs("t1", &["node"], status)]))).remove(0)
    };
    for app in ["codebuddy", "codebuddy-code"] {
        let (name, _, icon) = row(app);
        assert_eq!((name.as_str(), icon), ("CodeBuddy", AgentIcon::Letter('C')));
    }
    assert_eq!(row("dsh").2, AgentIcon::Letter('D'));
    assert_eq!(row("zsh").2, AgentIcon::Generic);
    // It is known by its program too.
    let silent = json!([runs("t1", &["codebuddy"], Value::Null)]);
    let silent = rows_of(&lists(&state, silent)).remove(0);
    assert_eq!(
        (silent.0.as_str(), silent.1),
        ("CodeBuddy", SidebarStatus::Unknown)
    );
}

#[test]
fn issue_214_an_agents_count_is_spoken() {
    let state = SidebarState::default();
    let mut agent = runs(
        "t2",
        &["claude"],
        json!({"state": "working", "app": "claude"}),
    );
    agent["labels"] = json!({"badge.count": "3", "badge.tone": "blocked"});
    let line = lists(&state, json!([agent])).agents.remove(0);
    let count = line.notes.count.unwrap_or_else(|| panic!("a count"));
    assert_eq!(count.text(), "3");
    assert_eq!(count.ink(), SidebarStatus::NeedsYou.dot_color());
    assert!(
        line.spoken(&HostName::new("pro-dev"))
            .ends_with(", count 3")
    );
}

/// The count is painted in the agent's row and in its tab, from one list.
#[gpui::test]
fn issue_214_the_count_is_drawn_and_goes_with_its_label(cx: &mut TestAppContext) {
    let (view, _receipts, root, cx) = crate::shell::sidebar::tests::agent_menu::herdr2(cx, "count");
    let says = |view: &Entity<Smoke>, cx: &mut VisualTestContext, labels: Value| {
        let agents = ["t1", "t2"].map(|address| {
            let status = json!({"state": "working", "app": "claude"});
            let mut agent = runs(address, &["claude"], status);
            agent["labels"] = labels.clone();
            agent
        });
        view.update(cx, |this, cx| {
            let core = this.terminal.core.as_ref();
            let mailbox = core.unwrap_or_else(|| panic!("core")).statuses_mailbox();
            let statuses = mailbox.note_now(&terminals(json!(agents)));
            assert!(mailbox.publish(statuses));
            cx.notify();
        });
        cx.run_until_parked();
    };
    let row: &'static str = format!("{H2_ROW}-count").leak();
    let tab = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        let at = view.read_with(cx, |this, _| {
            let mut tabs = this.core_tabs().into_iter();
            tabs.position(|tab| tab.panes.iter().any(|pane| pane == "t1"))
        });
        let at = at.unwrap_or_else(|| panic!("the tab of t1"));
        let id: &'static str = format!("shell-tab-{at}-count").leak();
        cx.debug_bounds(id).is_some()
    };
    says(&view, cx, json!({"badge.count": "3"}));
    assert!(cx.debug_bounds(row).is_some());
    assert!(tab(&view, cx));
    says(&view, cx, json!({}));
    assert!(cx.debug_bounds(row).is_none());
    assert!(!tab(&view, cx));
    end_herdr2(&view, cx, &root);
}

/// Marks that reorder the text around them stay out of every host text.
#[test]
fn a_hosts_text_cannot_reorder_the_row() {
    let state = SidebarState::default();
    let host = HostName::new("pro-dev");
    let status = json!({"state": "idle", "app": "claude", "title": "Fix\u{202e}",
                        "msg": "\u{2066}done\u{202e} \u{200f}now"});
    let evil = runs("t1", &["claude-\u{0077}\u{202e}x"], status);
    let line = lists(&state, json!([evil])).agents.remove(0);
    assert_eq!(
        line.second_line(&host, false),
        "done now · default · pro-dev"
    );
    assert_eq!(line.shown, "Fix");
    let long = "m".repeat(100_000);
    let status = json!({"state": "idle", "app": "claude", "title": "Fix", "msg": long});
    let line = lists(&state, json!([runs("t1", &["claude"], status)]))
        .agents
        .remove(0);
    assert!(line.spoken(&host).chars().count() < 300);
}

/// Equal terminal ids on two hosts, and in two sessions of one, keep their own
/// counts.
#[test]
fn equal_ids_do_not_share_their_facts() {
    let state = SidebarState::default();
    let listed = |count: &str| {
        let mut agent = runs("t1", &["claude"], json!({"state": "idle", "app": "claude"}));
        agent["labels"] = json!({"badge.count": count});
        let mailbox = StatusMailbox::default();
        let statuses = mailbox.note_now(&terminals(json!([agent])));
        (statuses, mailbox.facts())
    };
    let counts = |host: &str, sessions: [(&str, &str); 2]| {
        let lists = sessions.map(|(name, count)| (name, listed(count)));
        let catalog = lists
            .iter()
            .flat_map(|(name, (statuses, _))| {
                let mut rows = rows::bootstrap_catalog(name, statuses);
                rows[0].statuses.clone_from(statuses);
                rows
            })
            .collect::<Vec<_>>();
        let facts = lists
            .iter()
            .map(|(name, (_, facts))| ((*name).to_owned(), facts.clone()));
        let published = rows::Published {
            current: "yebisu",
            catalog: &catalog,
            statuses: &lists[0].1.0,
            facts: &facts.collect(),
        };
        let (_, lines, _) = rows::content((host, 1), published, &state);
        lines
            .iter()
            .map(|line| line.notes.count.map(|count| count.value))
            .collect::<Vec<_>>()
    };
    let a = counts("a", [("yebisu", "1"), ("other", "2")]);
    let b = counts("b", [("yebisu", "3"), ("other", "4")]);
    assert_eq!((a, b), (vec![Some(1), Some(2)], vec![Some(3), Some(4)]));
}
