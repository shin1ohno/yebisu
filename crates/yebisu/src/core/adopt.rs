//! Terminals a tool started for a place in the shared layout (issue 1814).
//!
//! `hc run` with `herdr.space` and `herdr.tab` labels asks for a tab without
//! writing the document; the official app takes such a terminal in (H-8 of
//! docs/herdr-app-document.md). When no such app runs, yebisu does, with the
//! same labels it gives its own terminals. A terminal without labels, or for a
//! space the document does not hold, stays where it is.
use super::{
    herdr_doc::{Axis, Intent, View, new_id},
    other_machine,
};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// Terminals taken in after one read; the rest wait for the next.
pub(super) const MAX_AT_ONCE: usize = 16;

/// Labelled terminals seen in no tab, and since when. Whoever started one may
/// be about to write its tab, so it is taken in at the second read only.
#[derive(Debug, Default)]
pub(super) struct Adopter {
    seen: BTreeMap<String, Instant>,
    /// Listed terminals that had a tab on this connection. Whoever took one
    /// out meant it, also while its program is still ending.
    placed: BTreeSet<String>,
}

impl Adopter {
    /// The intents for `terminals`, the first one last, listed after `view` was read at `now`.
    pub(super) fn observe(
        &mut self,
        view: &View,
        terminals: &[Terminal],
        now: Instant,
        grace: Duration,
    ) -> Vec<Intent> {
        let placed = |address: &str| {
            let mut tabs = view.spaces.iter().flat_map(|space| &space.tabs);
            tabs.any(|tab| tab.terminals.iter().any(|known| known == address))
        };
        let known = terminals.iter().map(|terminal| &terminal.address);
        self.placed = known
            .filter(|address| self.placed.contains(*address) || placed(address))
            .cloned()
            .collect();
        let waiting = terminals.iter().filter(|terminal| {
            terminal.state == TerminalState::Live
                && other_machine(&terminal.address).is_none()
                && !self.placed.contains(&terminal.address)
        });
        let mut seen = BTreeMap::new();
        let mut intents = Vec::new();
        for terminal in waiting {
            let label = |name| terminal.labels.get(name).filter(|id| usable(id));
            let (Some(space), Some(tab)) = (label("herdr.space"), label("herdr.tab")) else {
                continue;
            };
            let address = &terminal.address;
            let since = self.seen.get(address).copied().unwrap_or(now);
            seen.insert(address.clone(), since);
            if now.saturating_duration_since(since) < grace || intents.len() >= MAX_AT_ONCE {
                continue;
            }
            intents.extend(place(view, space, tab, address));
        }
        self.seen = seen;
        intents.reverse();
        intents
    }
}

impl Adopter {
    /// Whether `terminal`, in no tab of `view`, gets its place back here.
    pub(super) fn takes(&self, view: &View, terminal: &Terminal) -> bool {
        let label = |name| terminal.labels.get(name).filter(|id| usable(id));
        let (Some(space), Some(tab)) = (label("herdr.space"), label("herdr.tab")) else {
            return false;
        };
        !self.placed.contains(&terminal.address)
            && place(view, space, tab, &terminal.address).is_some()
    }
}

/// `terminal` in `tab` of `space`: a new tab, or a pane after the last one of
/// a tab that is there and that yebisu may change.
fn place(view: &View, space: &str, tab: &str, terminal: &str) -> Option<Intent> {
    let known = view.spaces.iter().find(|known| known.id == space)?;
    let elsewhere = view.spaces.iter().flat_map(|space| &space.tabs);
    let there = known.tabs.iter().find(|known| known.id == tab);
    if there.is_none() && elsewhere.into_iter().any(|known| known.id == tab) {
        // The tab was moved to another space: the label is out of date.
        return None;
    }
    let Some(there) = there else {
        return Some(Intent::NewTab {
            space: space.to_owned(),
            tab_id: tab.to_owned(),
            pane_id: new_id("p").ok()?,
            terminal: terminal.to_owned(),
        });
    };
    let last = there.terminals.last().filter(|_| there.writable)?;
    Some(Intent::Split {
        terminal: last.clone(),
        axis: Axis::Row,
        new_pane: new_id("p").ok()?,
        new_container: new_id("s").ok()?,
        new_terminal: terminal.to_owned(),
    })
}

/// An id of a sane size; the document's own checks refuse the rest.
fn usable(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}
