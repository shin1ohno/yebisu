//! L3 sidebar tests (plan v2 7.8), one file per topic.
use super::*;

#[path = "sidebar_tests/agent_menu.rs"]
pub(crate) mod agent_menu;
#[path = "sidebar_tests/agent_menu_gates.rs"]
mod agent_menu_gates;
#[path = "sidebar_tests/agent_menu_propagation.rs"]
mod agent_menu_propagation;
#[path = "sidebar_tests/agent_step.rs"]
mod agent_step;
#[path = "sidebar_tests/family.rs"]
mod family;
#[path = "sidebar_tests/forward.rs"]
mod forward;
#[path = "sidebar_tests/host_order.rs"]
mod host_order;
#[path = "sidebar_tests/hosts_rows.rs"]
mod hosts_rows;
#[path = "sidebar_tests/identity.rs"]
mod identity;
#[path = "sidebar_tests/issues.rs"]
mod issues;
#[path = "sidebar_tests/keyboard_cursor.rs"]
mod keyboard_cursor;
#[path = "sidebar_tests/keyboard_edges.rs"]
mod keyboard_edges;
#[path = "sidebar_tests/long_press.rs"]
mod long_press;
#[path = "sidebar_tests/machine_color.rs"]
mod machine_color;
#[path = "sidebar_tests/menu_regression.rs"]
mod menu_regression;
#[path = "sidebar_tests/order.rs"]
mod order;
#[path = "sidebar_tests/ported_rows.rs"]
mod ported_rows;
#[path = "sidebar_tests/receive.rs"]
mod receive;
#[path = "sidebar_tests/rows.rs"]
mod rows;
#[path = "sidebar_tests/status.rs"]
mod status;
#[path = "sidebar_tests/tap.rs"]
mod tap;
#[path = "sidebar_tests/w0i1_compact_open.rs"]
mod w0i1_compact_open;
#[path = "sidebar_tests/wave1.rs"]
mod wave1;
#[path = "sidebar_tests/worktrees.rs"]
mod worktrees;

/// A Herdr 1 snapshot fixture with one space, one tab and one agent.
fn fixture() -> sheprd_client::protocol::ClientShellSnapshot {
    serde_json::from_str(crate::mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"))
}

fn row(host: &str, pane: &str, name: &str, status: SidebarStatus, received: u64) -> AgentRow {
    AgentRow {
        identity: AgentIdentity {
            host: host.into(),
            kind: HerdrKind::Herdr1,
            pane: pane.into(),
        },
        name: name.into(),
        tab: 1,
        status,
        received,
        icon: agent_icon::AgentIcon::Generic,
    }
}

fn names(rows: &[AgentRow]) -> Vec<&str> {
    rows.iter().map(|r| r.name.as_str()).collect()
}
