//! Agent-kind icons: the fork's identity table, the embedded files, and the
//! sidebar AGENTS row and rail row that draw them, and the space row that
//! does not.
use super::*;
use crate::{
    app::Smoke,
    core::{SessionInfo, TabInfo},
    shell::{
        HerdrKind,
        herdr2_frame::{CoreStatus, session::catalog_content},
        sidebar::{
            SPACE_ROW_HEIGHT, SidebarState,
            model::{HostEntry, HostLink, SpaceInput, agents_list, snapshot_content, space_entry},
        },
        sidebar_status::SidebarStatus,
        style::metric,
    },
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, px, size};
use sheprd_client::protocol::ClientShellSnapshot;
use std::sync::Arc;

/// The fork's `agent_icons!` table (herdr-gpui 9327f4482faeb0b9ccfb086c912a300a98ebad61,
/// crates/sheprd-gpui/src/icons.rs:66-92) in its order, without `omo`.
const FORK: &[(&str, AgentIcon)] = &[
    ("pi", AgentIcon::Pi),
    ("claude", AgentIcon::Claude),
    ("codex", AgentIcon::Codex),
    ("gemini", AgentIcon::Gemini),
    ("cursor", AgentIcon::Cursor),
    ("devin", AgentIcon::Devin),
    ("agy", AgentIcon::Antigravity),
    ("cline", AgentIcon::Cline),
    ("omp", AgentIcon::Omp),
    ("mastracode", AgentIcon::Mastracode),
    ("opencode", AgentIcon::OpenCode),
    ("copilot", AgentIcon::Copilot),
    ("kimi", AgentIcon::Kimi),
    ("kiro", AgentIcon::Kiro),
    ("droid", AgentIcon::Droid),
    ("amp", AgentIcon::Amp),
    ("grok", AgentIcon::Grok),
    ("hermes", AgentIcon::Hermes),
    ("kilo", AgentIcon::Kilo),
    ("qodercli", AgentIcon::Qodercli),
    ("qwen", AgentIcon::Qwen),
    ("letta", AgentIcon::Letta),
    ("maki", AgentIcon::Maki),
    ("muse", AgentIcon::Muse),
];

#[test]
fn every_fork_identity_maps_to_its_icon() {
    for (identity, icon) in FORK {
        assert_eq!(
            AgentIcon::from_identity(Some(identity)),
            *icon,
            "{identity}"
        );
        assert_eq!(icon.label(), *identity);
    }
    assert_eq!(
        AgentIcon::ALL.len(),
        FORK.len() + 1,
        "the table plus generic"
    );
}

#[test]
fn identities_match_without_regard_to_case() {
    for (identity, icon) in FORK {
        let upper = identity.to_ascii_uppercase();
        let mut title = identity.to_string();
        title[..1].make_ascii_uppercase();
        assert_eq!(AgentIcon::from_identity(Some(&upper)), *icon, "{upper}");
        assert_eq!(AgentIcon::from_identity(Some(&title)), *icon, "{title}");
    }
}

#[test]
fn unknown_empty_missing_and_omo_identities_are_generic() {
    for identity in [
        None,
        Some(""),
        Some("unknown"),
        Some("claude code"),
        Some(" claude"),
        Some("codex2"),
        // The fork's PNG mark has no license record (controller 2026-11-23).
        Some("omo"),
        Some("generic"),
    ] {
        assert_eq!(
            AgentIcon::from_identity(identity),
            AgentIcon::Generic,
            "{identity:?}"
        );
    }
}

#[test]
fn each_icon_embeds_its_unchanged_svg_and_no_file_is_unused() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    for icon in AgentIcon::ALL {
        let path = folder.join(format!("agent-{}.svg", icon.label()));
        let file = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(icon.bytes(), file.as_slice(), "{}", icon.label());
        assert!(icon.bytes().starts_with(b"<svg"), "{}", icon.label());
    }
    let mut shipped = std::fs::read_dir(&folder)
        .unwrap_or_else(|e| panic!("{}: {e}", folder.display()))
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("agent-"))
        .collect::<Vec<_>>();
    shipped.sort();
    let mut mapped = AgentIcon::ALL
        .iter()
        .map(|icon| format!("agent-{}.svg", icon.label()))
        .collect::<Vec<_>>();
    mapped.sort();
    assert_eq!(shipped, mapped);
}

fn fixture() -> ClientShellSnapshot {
    serde_json::from_str(include_str!("../../../fixtures/endpoint-snapshot-v1.json"))
        .unwrap_or_else(|error| panic!("endpoint fixture: {error}"))
}

#[test]
fn a_generic_daemon_identity_falls_back_to_the_display_name() {
    let mut agent = fixture().agents.remove(0);
    assert_eq!(AgentIcon::of_agent(&agent), AgentIcon::Claude);
    agent.agent = Some("acp".into());
    agent.display_agent = Some("Codex".into());
    assert_eq!(AgentIcon::of_agent(&agent), AgentIcon::Codex);
    agent.agent = Some("claude".into());
    assert_eq!(
        AgentIcon::of_agent(&agent),
        AgentIcon::Claude,
        "identity wins"
    );
    agent.agent = None;
    agent.display_agent = None;
    assert_eq!(AgentIcon::of_agent(&agent), AgentIcon::Generic);
}

#[test]
fn herdr1_agent_rows_carry_the_agent_icon_and_space_rows_keep_their_detail() {
    let state = SidebarState::default();
    let (spaces, lines) = snapshot_content("pro-dev", &fixture(), &state);
    assert_eq!(lines[0].row.icon, AgentIcon::Claude);
    assert!(spaces[0].detail.contains(" · "), "{}", spaces[0].detail);
    let empty = space_entry(
        HerdrKind::Herdr1,
        SpaceInput {
            id: "w2".into(),
            name: "empty".into(),
            tabs: 1,
            branch: None,
            current: false,
        },
        &[],
    );
    assert_eq!(empty.detail, "No agent");
}

fn core_status(address: &str, app: &str) -> CoreStatus {
    CoreStatus {
        address: address.into(),
        status: Some(
            serde_json::from_value(serde_json::json!({
                "app": app,
                "state": "working",
                "title": format!("agent {address}"),
            }))
            .unwrap_or_else(|e| panic!("wire status: {e}")),
        ),
    }
}

/// The session `default` with `panes` in its one tab.
fn session(panes: &[&str]) -> SessionInfo {
    SessionInfo {
        name: "default".into(),
        tabs: vec![TabInfo {
            id: "default".into(),
            label: "default".into(),
            active: true,
            panes: panes.iter().map(|pane| (*pane).into()).collect(),
            focused_pane: 0,
            vertical: false,
            auto_name: false,
            tree: None,
            zoomed: false,
            protected: false,
            blocks: Default::default(),
        }],
        confirmed: true,
        core_id: None,
        statuses: Vec::new(),
        created: 0,
        doc: None,
    }
}

#[test]
fn herdr2_agent_rows_take_the_icon_from_the_status_app() {
    // Status.app as Claude Code 2.1.330 and Codex 0.167.0 report it on
    // pro-dev's Herdr 2 (2026-11-23), and a program that names nothing.
    let statuses = vec![
        core_status("t1", "claude-code"),
        core_status("t2", "codex"),
        core_status("t3", ""),
    ];
    let session = session(&["t1", "t2", "t3"]);
    let state = SidebarState::default();
    let (spaces, lines) = catalog_content("pro-dev", 1, "default", &[session], &statuses, &state);
    let icons = lines
        .iter()
        .map(|line| (line.row.identity.pane.as_str(), line.row.icon))
        .collect::<Vec<_>>();
    assert_eq!(
        icons,
        [
            ("t1", AgentIcon::Claude),
            ("t2", AgentIcon::Codex),
            ("t3", AgentIcon::Generic)
        ]
    );
    assert_eq!(spaces[0].detail, "agent t1 · Working");
}

/// herdr-app #280: an agent that runs has a row, under the mark of its kind.
#[test]
fn issue_280_opencode2_is_listed_as_opencode() {
    let statuses = [core_status("t1", "opencode2")];
    let state = SidebarState::default();
    let sessions = [session(&["t1"])];
    let (_, lines) = catalog_content("pro-dev", 1, "default", &sessions, &statuses, &state);
    let [line] = lines.as_slice() else {
        panic!("one row: {lines:?}")
    };
    assert_eq!(line.row.identity.pane, "t1");
    assert_eq!(line.row.icon, AgentIcon::OpenCode);
    assert_eq!(line.row.status, SidebarStatus::Working);
}

/// App Store review 14901286124: agents of every kind and host are in one
/// list, each with its own mark.
#[test]
fn review_14901286124_agents_of_all_kinds_and_hosts_are_in_one_list() {
    let state = SidebarState::default();
    let host = |name: &str, apps: [&str; 2]| {
        let statuses = [core_status("t1", apps[0]), core_status("t2", apps[1])];
        let sessions = [session(&["t1", "t2"])];
        let (spaces, lines) = catalog_content(name, 1, "default", &sessions, &statuses, &state);
        HostEntry::new(name, HerdrKind::Herdr2, HostLink::Connected).with_content(spaces, lines)
    };
    let hosts = [
        host("one", ["codex", "claude"]),
        host("two", ["agy", "grok"]),
    ];
    let listed = agents_list(&hosts)
        .into_iter()
        .map(|line| (line.row.identity.host, line.row.icon))
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        [
            ("one".to_owned(), AgentIcon::Codex),
            ("one".to_owned(), AgentIcon::Claude),
            ("two".to_owned(), AgentIcon::Antigravity),
            ("two".to_owned(), AgentIcon::Grok),
        ]
    );
}

/// Herdr's other names (herdrdev/herdr e8d7d97, src/detect/mod.rs:198-228).
const HERDR_ALIASES: &[(&str, AgentIcon)] = &[
    ("claude-code", AgentIcon::Claude),
    ("cursor-agent", AgentIcon::Cursor),
    ("devin-cli", AgentIcon::Devin),
    ("devin cli", AgentIcon::Devin),
    ("antigravity", AgentIcon::Antigravity),
    ("antigravity-cli", AgentIcon::Antigravity),
    (".cline", AgentIcon::Cline),
    ("mastra-code", AgentIcon::Mastracode),
    ("mastra code", AgentIcon::Mastracode),
    ("opencode2", AgentIcon::OpenCode),
    ("open-code", AgentIcon::OpenCode),
    ("github-copilot", AgentIcon::Copilot),
    ("ghcs", AgentIcon::Copilot),
    ("kimi-code", AgentIcon::Kimi),
    ("kimi code", AgentIcon::Kimi),
    ("kiro-cli", AgentIcon::Kiro),
    ("amp-local", AgentIcon::Amp),
    ("grok-build", AgentIcon::Grok),
    ("hermes-agent", AgentIcon::Hermes),
    ("kilo-code", AgentIcon::Kilo),
    ("kilo code", AgentIcon::Kilo),
    ("qoderclicn", AgentIcon::Qodercli),
    ("qoder", AgentIcon::Qodercli),
    ("qodercn", AgentIcon::Qodercli),
    ("qwen-code", AgentIcon::Qwen),
    ("qwen code", AgentIcon::Qwen),
    ("letta-code", AgentIcon::Letta),
    ("letta code", AgentIcon::Letta),
    ("muse-code", AgentIcon::Muse),
    ("muse-cli", AgentIcon::Muse),
];

#[test]
fn herdr2_status_apps_resolve_like_herdr_agent_labels() {
    for (identity, icon) in FORK {
        assert_eq!(AgentIcon::from_app(Some(identity)), *icon, "{identity}");
    }
    for (alias, icon) in HERDR_ALIASES {
        assert_eq!(AgentIcon::from_app(Some(alias)), *icon, "{alias}");
        let upper = alias.to_ascii_uppercase();
        assert_eq!(AgentIcon::from_app(Some(&upper)), *icon, "{upper}");
    }
    for (app, icon) in [
        (" Claude-Code ", AgentIcon::Claude),
        ("/usr/local/bin/codex", AgentIcon::Codex),
        ("C:\\Tools\\codex.exe", AgentIcon::Codex),
        ("claude-code.js", AgentIcon::Claude),
        ("muse-bin-2.4.1", AgentIcon::Muse),
    ] {
        assert_eq!(AgentIcon::from_app(Some(app)), icon, "{app:?}");
    }
    for app in [None, Some(""), Some("zsh"), Some("omo"), Some("muse-bin-x")] {
        assert_eq!(AgentIcon::from_app(app), AgentIcon::Generic, "{app:?}");
    }
}

fn show(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.select_host("pro-dev");
        // The board shows the sidebar; hiding it shows the rail.
        this.actions.board_hidden = false;
        this.shell.fit.window_controls = Some(gpui::Edges::default());
        this.terminal.live.connected = true;
        this.terminal.live.snapshot = Some(Arc::new(fixture()));
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

/// `debug_bounds` takes a `'static` selector; these are built per row.
fn drawn(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector.to_owned().leak())
}

fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    drawn(cx, selector).unwrap_or_else(|| panic!("{selector} was not drawn"))
}

/// The icon is `place.size` square, inside its row, `place.gap` before `next`.
fn assert_icon_before(cx: &mut VisualTestContext, row: &str, icon: &str, next: &str, place: Place) {
    let row = bounds(cx, row);
    let icon = bounds(cx, icon);
    let next = bounds(cx, next);
    assert_eq!(icon.size, size(px(place.size), px(place.size)));
    assert!(row.origin.x <= icon.origin.x && icon.right() <= row.right());
    assert!(row.origin.y <= icon.origin.y && icon.bottom() <= row.bottom());
    assert_eq!(next.origin.x - icon.right(), px(place.gap));
}

#[gpui::test]
fn the_agents_row_draws_the_icon_before_the_name(cx: &mut TestAppContext) {
    let (_, cx) = show(cx);
    let row = "sidebar-agent-pro-dev-w1:p1";
    assert_icon_before(
        cx,
        row,
        &format!("{row}-agent-icon-claude"),
        &format!("{row}-name"),
        AGENTS,
    );
}

/// Nothing named `<row>-agent-icon-<label>` is drawn for any agent kind, and
/// the summary line starts at the detail indent where the icon used to sit.
fn assert_space_row_without_icon(cx: &mut VisualTestContext, row: &str) {
    for icon in AgentIcon::ALL {
        let selector = format!("{row}-agent-icon-{}", icon.label());
        assert!(drawn(cx, &selector).is_none(), "{selector} was drawn");
    }
    let row_bounds = bounds(cx, row);
    let detail = bounds(cx, &format!("{row}-detail"));
    assert_eq!(
        detail.origin.x - row_bounds.origin.x,
        px(metric::SPACE_INDENT + metric::DETAIL_INDENT),
        "the summary text starts where the icon was"
    );
    assert_eq!(row_bounds.size.height, px(SPACE_ROW_HEIGHT));
}

#[gpui::test]
fn the_hosts_space_row_draws_no_agent_icon(cx: &mut TestAppContext) {
    let (_, cx) = show(cx);
    assert_space_row_without_icon(cx, "sidebar-space-pro-dev-w1");
    let agent = "sidebar-agent-pro-dev-w1:p1";
    assert!(
        drawn(cx, &format!("{agent}-agent-icon-claude")).is_some(),
        "the AGENTS row keeps its icon"
    );
}

#[gpui::test]
fn the_compact_sidebar_space_row_draws_no_agent_icon(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(340.), px(1000.)));
    view.update(cx, |this, cx| {
        this.select_host("pro-dev");
        this.terminal.live.connected = true;
        this.terminal.live.snapshot = Some(Arc::new(fixture()));
        cx.notify();
    });
    cx.run_until_parked();
    let menu = bounds(cx, "shell-compact-menu");
    cx.simulate_click(menu.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(drawn(cx, "shell-compact-sidebar").is_some(), "panel open");
    assert!(drawn(cx, "sidebar-host-pro-dev").is_some(), "host row");
    assert_space_row_without_icon(cx, "sidebar-space-pro-dev-w1");
    assert!(
        drawn(cx, "sidebar-agent-pro-dev-w1:p1-agent-icon-claude").is_some(),
        "the AGENTS row keeps its icon"
    );
}

#[test]
fn the_canvas_sizes_and_ink() {
    assert_eq!(AGENTS, Place { size: 14., gap: 5. });
    assert_eq!(RAIL, Place { size: 12., gap: 4. });
    assert_eq!(INK, 0xacb2bb);
}
