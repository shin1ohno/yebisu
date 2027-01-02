//! L8 tests (plan v2 7.14), one file per topic.
use super::{session as rows, *};
use crate::shell::{
    ChromeState,
    sidebar::{SidebarState, model::HostLink},
};

#[path = "herdr2_frame_tests/agent_places.rs"]
mod agent_places;
#[path = "herdr2_frame_tests/attach_views.rs"]
mod attach_views;
#[path = "herdr2_frame_tests/chrome.rs"]
mod chrome;
#[path = "herdr2_frame_tests/connection.rs"]
mod connection;
#[path = "herdr2_frame_tests/doc_rows.rs"]
mod doc_rows;
#[path = "herdr2_frame_tests/entry.rs"]
mod entry;
#[path = "herdr2_frame_tests/hidden_rows.rs"]
mod hidden_rows;
#[path = "herdr2_frame_tests/kin_rows.rs"]
mod kin_rows;
#[path = "herdr2_frame_tests/names.rs"]
mod names;
#[path = "herdr2_frame_tests/offline_doc_rows.rs"]
mod offline_doc_rows;
#[path = "herdr2_frame_tests/offline_rows.rs"]
mod offline_rows;
#[path = "herdr2_frame_tests/panes.rs"]
mod panes_tests;
#[path = "herdr2_frame_tests/reconnect_rows.rs"]
mod reconnect_rows;
#[path = "herdr2_frame_tests/session.rs"]
mod session;
#[path = "herdr2_frame_tests/sidebar.rs"]
mod sidebar;
#[path = "herdr2_frame_tests/status.rs"]
mod status;
#[path = "herdr2_frame_tests/tab_titles.rs"]
mod tab_titles;
#[path = "herdr2_frame_tests/wave1.rs"]
mod wave1;

/// A raw status as herdr-core sends it; `None` is a terminal whose program
/// reported nothing.
fn raw(address: &str, state: Option<&str>) -> CoreStatus {
    let status = state.map(|state| {
        serde_json::from_value(serde_json::json!({
            "app": "claude",
            "state": state,
            "title": format!("agent {address}"),
        }))
        .unwrap_or_else(|e| panic!("wire status {state}: {e}"))
    });
    CoreStatus {
        address: address.into(),
        status,
    }
}

fn herdr2(connected: bool) -> ChromeState {
    ChromeState {
        kind: HerdrKind::Herdr2,
        connected,
        ..ChromeState::default()
    }
}

/// A connected Herdr 2 host with these terminals, as the sidebar draws it.
fn connected_host(
    host: &str,
    statuses: &[CoreStatus],
    state: &SidebarState,
) -> crate::shell::sidebar::model::HostEntry {
    host_entry(host, HostLink::Connected, statuses, state)
}

fn host_entry(
    host: &str,
    link: HostLink,
    statuses: &[CoreStatus],
    state: &SidebarState,
) -> crate::shell::sidebar::model::HostEntry {
    let mut entry = crate::shell::sidebar::model::HostEntry::new(host, HerdrKind::Herdr2, link);
    entry.generation = 1;
    rows::host_entry(
        entry,
        HERDR2_SESSION,
        (&rows::bootstrap_catalog(HERDR2_SESSION, statuses), &[]),
        statuses,
        state,
    )
}
#[path = "herdr2_frame_tests/unplaced_row.rs"]
mod unplaced_row;
