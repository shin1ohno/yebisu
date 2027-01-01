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
            model::{SpaceInput, snapshot_content, space_entry},
        },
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

#[test]
fn herdr2_agent_rows_take_the_icon_from_the_status_app() {
    // Status.app as Claude Code 2.1.330 and Codex 0.167.0 report it on
    // pro-dev's Herdr 2 (2026-11-23), and a program that names nothing.
    let statuses = vec![
        core_status("t1", "claude-code"),
        core_status("t2", "codex"),
        core_status("t3", ""),
    ];
    let session = SessionInfo {
        name: "default".into(),
        tabs: vec![TabInfo {
            id: "default".into(),
            label: "default".into(),
            active: true,
            panes: vec!["t1".into(), "t2".into(), "t3".into()],
            focused_pane: 0,
            vertical: false,
            auto_name: false,
            tree: None,
            zoomed: false,
            protected: false,
        }],
        confirmed: true,
        core_id: None,
        statuses: Vec::new(),
        created: 0,
        doc: None,
    };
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

/// dc-p5p6/p6-4.3 and dc-r3r4/r4-5.2: every kind Herdr names is told by an
/// icon of its own, the rest by the generic one, and a row takes the kind from
/// its own host's snapshot: both hosts use the same pane IDs.
#[gpui::test]
fn every_agent_of_both_hosts_has_the_icon_of_its_kind(cx: &mut TestAppContext) {
    let known = FORK
        .iter()
        .map(|(identity, _)| (Some(*identity), *identity));
    let unknown = [
        (Some("mystery-bot"), "generic"),
        (Some("omo"), "generic"),
        (Some(""), "generic"),
        (None, "generic"),
    ];
    let mut kinds: Vec<(Option<&str>, &str)> = known.chain(unknown).collect();
    let agents = |kinds: &[(Option<&str>, &str)]| {
        let mut snapshot = fixture();
        let (agent, pane) = (snapshot.agents[0].clone(), snapshot.panes[0].clone());
        snapshot.agents.clear();
        snapshot.panes.clear();
        for (index, (kind, _)) in kinds.iter().enumerate() {
            let mut agent = agent.clone();
            agent.pane_id = format!("w1:p{}", index + 1);
            agent.agent = kind.map(str::to_owned);
            agent.display_agent = None;
            let mut pane = pane.clone();
            pane.pane_id.clone_from(&agent.pane_id);
            pane.focused = index == 0;
            snapshot.agents.push(agent);
            snapshot.panes.push(pane);
        }
        Arc::new(snapshot)
    };
    let (view, cx) = show(cx);
    let mut hosts = vec![("pro-dev", kinds.clone())];
    kinds.rotate_left(5);
    hosts.push(("work-pro", kinds));
    view.update(cx, |this, cx| {
        this.terminal.live.snapshot = Some(agents(&hosts[0].1));
        let hidden = this.board.hidden.entry("work-pro".into()).or_default();
        hidden.reconnect.target = "work-pro".into();
        hidden.live.connected = true;
        hidden.live.snapshot = Some(agents(&hosts[1].1));
        cx.notify();
    });
    cx.run_until_parked();
    for (host, kinds) in &hosts {
        for (index, (kind, label)) in kinds.iter().enumerate() {
            let row = format!("sidebar-agent-{host}-w1:p{}", index + 1);
            let shown: Vec<_> = AgentIcon::ALL
                .iter()
                .map(|icon| icon.label())
                .filter(|label| drawn(cx, &format!("{row}-agent-icon-{label}")).is_some())
                .collect();
            assert_eq!(
                shown,
                [*label],
                "dc-p5p6/p6-4.3 dc-r3r4/r4-5.2 {host}: the icon of {kind:?}"
            );
        }
    }
    // No word tells an unknown kind: with the same title, status and space
    // every row has the same words and leaves its name the same room.
    let lines = view.update(cx, |this, _| this.sidebar_rows("").agents);
    let listed: usize = hosts.iter().map(|(_, kinds)| kinds.len()).sum();
    assert_eq!(lines.len(), listed);
    let mut rows = lines.iter().map(|line| {
        let id = &line.row.identity;
        let name = bounds(cx, &format!("sidebar-agent-{}-{}-name", id.host, id.pane));
        let shown = line.shown.trim_end_matches(&id.pane).to_owned();
        (shown, line.row.status, line.space.clone(), name.size)
    });
    let first = rows.next().unwrap_or_else(|| panic!("no row"));
    for (row, line) in rows.zip(&lines[1..]) {
        assert_eq!(row, first, "dc-p5p6/p6-4.3: the words of {:?}", line.row);
    }
    // An icon of its own: no two kinds are drawn alike.
    let pictures: std::collections::BTreeSet<_> =
        AgentIcon::ALL.iter().map(|icon| icon.bytes()).collect();
    assert_eq!(pictures.len(), AgentIcon::ALL.len(), "dc-r3r4/r4-5.2");
}
