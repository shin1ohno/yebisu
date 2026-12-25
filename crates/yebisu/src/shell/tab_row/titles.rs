//! What a Herdr 2 tab is called that nobody named: the live title of the
//! program in it, as AGENTS calls the same terminal. It is only drawn, never
//! written to the document, so another name can follow it at any time.
use crate::{app::Smoke, core::TabInfo, core::kin::Fact, shell::herdr2_frame::session::one_line};

impl Smoke {
    /// The title each of `tabs` follows; `None` for a tab with a name of its
    /// own and for one where no program says what it does.
    pub(super) fn followed_titles(&self, tabs: &[TabInfo]) -> Vec<Option<String>> {
        let Some(core) = self
            .terminal
            .core
            .as_ref()
            .filter(|_| tabs.iter().any(|tab| tab.auto_name))
        else {
            return vec![None; tabs.len()];
        };
        let statuses = core.statuses().unwrap_or_default();
        let facts = core.facts();
        let facts = facts.get(core.name());
        let title = |address: &String| {
            let status = statuses
                .iter()
                .find(|entry| entry.address == *address)
                .and_then(|entry| entry.status.as_ref());
            let said = status.map(|status| one_line(&status.title));
            let app = status.map_or("", |status| status.app.as_str());
            said.filter(|title| !title.is_empty()).or_else(|| {
                let fact: &Fact = facts?.get(address)?;
                fact.task(app).map(one_line)
            })
        };
        tabs.iter()
            .map(|tab| {
                if !tab.auto_name {
                    return None;
                }
                // The pane in use speaks for its tab, else the first that can.
                let focused = tab.panes.get(tab.focused_pane);
                focused.into_iter().chain(&tab.panes).find_map(title)
            })
            .collect()
    }
}
