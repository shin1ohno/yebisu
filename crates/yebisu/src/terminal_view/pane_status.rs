//! What a pane's frame says beside the focus: an agent in another pane of
//! the split that waits for the user, failed or finished (herdr-app #655),
//! and the flat shadow of Settings › Display (herdr-app #1517).
use super::TerminalView;
use crate::shell::{
    herdr2_frame::core_status_to_sidebar,
    sidebar_status::{SidebarStatus, from_agent_status},
    style::color,
};
use sheprd_client::protocol::ClientShellSnapshot;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PaneFrames {
    pub(crate) shadow: bool,
    /// The outline of each pane whose agent wants attention.
    pub(crate) inks: BTreeMap<String, u32>,
    /// The pane held by its grip, drawn dimmed, and where it would go
    /// (`shell/pane_grip.rs`).
    pub(crate) held: Option<String>,
    pub(crate) landing: Option<gpui::Bounds<gpui::Pixels>>,
}

/// The outline of a pane without the focus whose agent is in `status`: the
/// colors of the sidebar. Working and idle agents ask for nothing.
pub(crate) fn attention(status: SidebarStatus) -> Option<u32> {
    match status {
        SidebarStatus::NeedsYou => Some(color::YELLOW),
        SidebarStatus::Error => Some(color::RED),
        SidebarStatus::Done => Some(color::GREEN),
        _ => None,
    }
}

impl TerminalView {
    /// The outlines of the panes of `snapshot` that want attention.
    pub(super) fn pane_inks(&self, snapshot: &ClientShellSnapshot) -> BTreeMap<String, u32> {
        let core = self.core.as_ref().filter(|_| self.core_mode);
        let statuses = core.and_then(crate::core::Session::statuses);
        let reported = statuses.into_iter().flatten().map(|entry| {
            let status = core_status_to_sidebar(Some(&entry));
            // Herdr 2 keeps Done after it was read, and a drawn pane is read.
            let status = Some(status).filter(|status| *status != SidebarStatus::Done);
            (entry.address, status.and_then(attention))
        });
        let agents = snapshot.agents.iter().filter(|_| core.is_none());
        let agents = agents.map(|agent| {
            let status = from_agent_status(agent.agent_status);
            (agent.pane_id.clone(), attention(status))
        });
        reported
            .chain(agents)
            .filter_map(|(pane, ink)| Some((pane, ink?)))
            .collect()
    }
}

#[cfg(test)]
#[path = "pane_status_tests.rs"]
mod tests;
