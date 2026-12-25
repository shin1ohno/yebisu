//! Live terminals that belong to a tab of the `herdr-app` document, by the
//! labels their app gave them, while no tab holds them: another app lost the
//! spaces, or a write never landed. They come back as iPad-only tabs.
//!
//! A terminal the user parked has no such label (the official app clears
//! it), so it stays where the user put it: in the row "Not in a space". A terminal on its way into the
//! document, or ending as its tab closes, is in no tab for a moment only, so
//! one counts as stranded after `grace`. One whose space is still there gets
//! its place in the document (`adopt.rs`): it only counts when that did not
//! work for much longer.
use super::{herdr_doc::View, other_machine, seen::Seen};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

/// How many times `grace` a terminal on its way back into its tab gets.
const ADOPTION: u32 = 5;

/// Since when each terminal of one connection is in no tab.
#[derive(Default)]
pub(super) struct Stranded(BTreeMap<String, Instant>);

impl Stranded {
    /// The stranded terminals of one read, those of one tab together.
    pub(super) fn observe(
        &mut self,
        (now, grace): (Instant, Duration),
        view: &View,
        terminals: &[Terminal],
        adopted: impl Fn(&Terminal) -> bool,
    ) -> Vec<Vec<String>> {
        let tabs = view.spaces.iter().flat_map(|space| &space.tabs);
        let held = tabs.flat_map(|tab| &tab.terminals).collect::<HashSet<_>>();
        let label = |terminal: &Terminal, key: &str| {
            let value = terminal.labels.get(key).cloned();
            value.filter(|value| !value.is_empty())
        };
        let mut before = std::mem::take(&mut self.0);
        let mut groups = Vec::<((String, String), Vec<String>)>::new();
        for terminal in terminals {
            let address = &terminal.address;
            let Some(space) = label(terminal, "herdr.space") else {
                continue;
            };
            if terminal.state != TerminalState::Live
                || other_machine(address).is_some()
                || held.contains(address)
            {
                continue;
            }
            let since = before.remove(address).unwrap_or(now);
            self.0.insert(address.clone(), since);
            let waited = now.saturating_duration_since(since);
            if waited < grace || (waited < grace * ADOPTION && adopted(terminal)) {
                continue;
            }
            // Without a tab label it is a tab of its own.
            let tab = label(terminal, "herdr.tab").unwrap_or_else(|| address.clone());
            let key = (space, tab);
            match groups.iter_mut().find(|(known, _)| *known == key) {
                Some((_, group)) => group.push(address.clone()),
                None => groups.push((key, vec![address.clone()])),
            }
        }
        groups.into_iter().map(|(_, group)| group).collect()
    }
}

/// The live terminals of this core's machine without a space's label, and
/// what each is called: parked ones, and those no app placed.
pub(super) fn unlabelled(terminals: &[Terminal], seen: &Seen) -> Vec<(String, String)> {
    terminals
        .iter()
        .filter(|terminal| {
            let space = terminal.labels.get("herdr.space");
            terminal.state == TerminalState::Live
                && other_machine(&terminal.address).is_none()
                && space.is_none_or(String::is_empty)
        })
        .map(|terminal| (terminal.address.clone(), seen.label(terminal)))
        .collect()
}
