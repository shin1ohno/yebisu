use super::TerminalView;
use sheprd_client::protocol::ClientShellSnapshot;
use std::{borrow::Cow, collections::BTreeMap};

/// The names Herdr 2's terminals were given, by address; empty on Herdr 1,
/// whose snapshot holds its panes' names.
pub(super) type Given = BTreeMap<String, String>;

/// A pane's name on its frame: what someone called it, then what tells it
/// from another pane of the same program, and the program itself last (#747).
pub(super) fn given_name<'a>(
    given: &'a Given,
    snapshot: &'a ClientShellSnapshot,
    id: &str,
    index: usize,
) -> Cow<'a, str> {
    match given.get(id).filter(|name| has_text(name)) {
        Some(name) => Cow::Borrowed(name),
        None => name(snapshot, id, index),
    }
}

fn name<'a>(snapshot: &'a ClientShellSnapshot, id: &str, index: usize) -> Cow<'a, str> {
    let label = snapshot
        .panes
        .iter()
        .find(|pane| pane.pane_id == id)
        .and_then(|pane| pane.label.as_deref())
        .filter(|label| has_text(label));
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == id)
        .and_then(|agent| {
            [
                agent.name.as_deref(),
                agent.terminal_title_stripped.as_deref(),
                agent.display_agent.as_deref(),
            ]
            .into_iter()
            .flatten()
            .find(|label| has_text(label))
        });
    label
        .or(agent)
        .map_or_else(|| Cow::Owned(format!("Pane {}", index + 1)), Cow::Borrowed)
}

impl TerminalView {
    /// The focused pane's name as its border shows it, while a coherent frame
    /// is on screen. A single pane has no border and counts as the first.
    pub(crate) fn focused_pane_name(&self) -> Option<String> {
        let (snapshot, surface) = self.coherent_frame()?;
        let id = snapshot.focused_pane_id.as_deref()?;
        let index = surface.panes.iter().position(|pane| pane.pane_id == id);
        Some(given_name(&self.given_names(), &snapshot, id, index.unwrap_or(0)).into_owned())
    }

    /// The names the panes and terminals of the shown host were given.
    pub(super) fn given_names(&self) -> Given {
        let core = self.core.as_ref().filter(|_| self.core_mode);
        core.map(|core| core.given_names(self.live.input_epoch))
            .unwrap_or_default()
    }
}

fn has_text(label: &str) -> bool {
    label
        .chars()
        .any(|ch| !ch.is_control() && !ch.is_whitespace())
}

#[cfg(test)]
#[path = "pane_names_tests.rs"]
mod tests;
