//! What the last lists say about each live terminal beside its status: the
//! title a tab without a name shows, and the folder its program is in.
//!
//! herdr-core leaves the foreground process out when it cannot read it (a
//! program that hides its folder). The folder seen last then stays, marked
//! as not confirmed; where the terminal began is never taken for it.
use super::{herdr_doc::SpaceView, other_machine};
use crate::shell::herdr2_frame::session::one_line;
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Facts {
    title: String,
    /// The reporting agent's program, as `plain` writes it.
    app: String,
    folder: String,
    /// `folder` comes from the last list, not from an earlier one.
    confirmed: bool,
}

/// The live terminals of the last list, by address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    facts: BTreeMap<String, Facts>,
    /// This core tells folders at all; without that, one it leaves out says
    /// nothing about its terminal.
    tells: bool,
}

impl Seen {
    /// Takes one list. A folder it does not say stays as seen before.
    pub(super) fn note(&mut self, terminals: &[Terminal]) {
        let mut before = std::mem::take(&mut self.facts);
        let live = terminals.iter().filter(|t| t.state == TerminalState::Live);
        self.facts = live
            .map(|terminal| {
                let old = before.remove(&terminal.address).unwrap_or_default();
                (terminal.address.clone(), facts(terminal, old.folder))
            })
            .collect();
        self.tells |= self.facts.values().any(|facts| facts.confirmed);
    }

    /// Takes the titles of a newer list; true when one changed.
    pub(super) fn take_titles(&mut self, newer: &Self) -> bool {
        let mut changed = false;
        for (address, new) in &newer.facts {
            let known = self.facts.entry(address.clone()).or_default();
            if known.title != new.title || known.app != new.app {
                known.title.clone_from(&new.title);
                known.app.clone_from(&new.app);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn title(&self, address: &str) -> Option<&str> {
        let title = self.facts.get(address)?.title.as_str();
        (!title.is_empty()).then_some(title)
    }

    /// Whether `name` is only the name of the agent that runs in `address`,
    /// as the official app names a tab it makes for one.
    pub(super) fn is_program(&self, address: &str, name: &str) -> bool {
        let app = self
            .facts
            .get(address)
            .map_or("", |facts| facts.app.as_str());
        !app.is_empty() && app == plain(name)
    }

    /// The folder seen last in `address`.
    pub(super) fn folder(&self, address: &str) -> Option<&str> {
        let folder = self.facts.get(address)?.folder.as_str();
        (!folder.is_empty()).then_some(folder)
    }

    /// The folder an unnamed `space` is called after, where its first
    /// terminal is, and whether the last list confirms it.
    pub(super) fn space_folder(&self, space: &SpaceView) -> (String, bool) {
        let mut terminals = space.tabs.iter().flat_map(|tab| &tab.terminals);
        let first = terminals
            .find(|address| other_machine(address).is_none() && self.facts.contains_key(*address))
            .and_then(|address| self.facts.get(address));
        match first {
            Some(facts) if facts.folder.is_empty() => (space.folder.clone(), !self.tells),
            Some(facts) => (facts.folder.clone(), facts.confirmed),
            None => (space.folder.clone(), true),
        }
    }
}

fn facts(terminal: &Terminal, before: String) -> Facts {
    let status = terminal.status.as_ref();
    // A name someone gave the terminal comes first, as on its pane (#747).
    let title = [
        terminal.name.as_deref(),
        status.map(|status| status.title.as_str()),
        terminal.title.as_deref(),
    ];
    let now = terminal.foreground.as_ref().map(|now| now.cwd.as_str());
    let now = now.filter(|folder| !folder.is_empty());
    Facts {
        title: title
            .into_iter()
            .flatten()
            .map(steady)
            .find(|title| !title.is_empty())
            .unwrap_or_default(),
        app: status.map(|status| plain(&status.app)).unwrap_or_default(),
        folder: now.map_or(before, str::to_owned),
        confirmed: now.is_some(),
    }
}

/// A title on one line, without the activity mark some agents animate in
/// front of it (`⠐ my-task`, `✳ my-task`): the tab's name stays still.
fn steady(title: &str) -> String {
    let title = one_line(title);
    let mark = |c: char| {
        matches!(
            c,
            '\u{2800}'..='\u{28ff}' | '✢' | '✳' | '✶' | '✻' | '✽' | '·'
        )
    };
    match title.split_once(' ') {
        Some((first, rest)) if first.chars().all(mark) => rest.trim_start().to_owned(),
        _ if title.chars().all(mark) => String::new(),
        _ => title,
    }
}

/// `Claude Code` and `claude-code` are one program.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .take(160)
        .collect()
}
