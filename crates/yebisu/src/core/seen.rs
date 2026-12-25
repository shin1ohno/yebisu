//! What the last lists say about each live terminal beside its status: what
//! a tab without a name is called, and the folder its program is in.
//!
//! One rule names panes and tabs (#747, #1446): the name a person gave, the
//! program's title, the program running now, the one the terminal began with.
//! herdr-core keeps a title when the program that set it ends. Only a shell's
//! title outlives another program, so one of an ended program is left out
//! until a new one is set.
//!
//! herdr-core leaves the foreground process out when it cannot read it (a
//! program that hides its folder). The folder seen last then stays, marked
//! as not confirmed; where the terminal began is never taken for it.
use super::{
    herdr_doc::SpaceView,
    other_machine,
    running::{base, is_shell},
};
use crate::shell::herdr2_frame::session::one_line;
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Facts {
    /// The name the terminal was given.
    name: String,
    /// The title of the agent's session or of the program, while it runs.
    title: String,
    /// The terminal's title as listed, and the program that ran when it was
    /// first listed.
    listed: String,
    titled_by: String,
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
                (terminal.address.clone(), facts(terminal, old))
            })
            .collect();
        self.tells |= self.facts.values().any(|facts| facts.confirmed);
    }

    /// Takes the titles of a newer list; true when one changed.
    pub(super) fn take_titles(&mut self, newer: &Self) -> bool {
        let mut changed = false;
        for (address, new) in &newer.facts {
            let known = self.facts.entry(address.clone()).or_default();
            if (&known.name, &known.title, &known.app) != (&new.name, &new.title, &new.app) {
                known.name.clone_from(&new.name);
                known.title.clone_from(&new.title);
                known.app.clone_from(&new.app);
                changed = true;
            }
        }
        changed
    }

    /// The given name, else the title.
    pub(super) fn title(&self, address: &str) -> Option<&str> {
        let facts = self.facts.get(address)?;
        let mut names = [facts.name.as_str(), facts.title.as_str()].into_iter();
        names.find(|name| !name.is_empty())
    }

    /// What a tab of `terminal`, noted before, is called without a document.
    pub(super) fn label(&self, terminal: &Terminal) -> String {
        match self.title(&terminal.address) {
            Some(title) => title.to_owned(),
            None => program_label(terminal),
        }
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

/// `Seen::label` for a terminal nothing was noted about yet.
pub(super) fn label(terminal: &Terminal) -> String {
    let mut seen = Seen::default();
    seen.note(std::slice::from_ref(terminal));
    seen.label(terminal)
}

/// The program running in it now, or the one it began with.
fn program_label(terminal: &Terminal) -> String {
    let began = terminal.argv.first().map(|arg| base(arg));
    [Some(program(terminal)), began]
        .into_iter()
        .flatten()
        .map(one_line)
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| "Shell".to_owned())
}

/// The program in the foreground; empty when the core does not say.
fn program(terminal: &Terminal) -> &str {
    let name = terminal.foreground.as_ref().and_then(|now| {
        let name = Some(now.name.as_str()).filter(|name| !name.is_empty());
        name.or_else(|| now.argv.first().map(String::as_str))
    });
    base(name.unwrap_or_default())
}

fn facts(terminal: &Terminal, before: Facts) -> Facts {
    let status = terminal.status.as_ref();
    let listed = terminal.title.clone().unwrap_or_default();
    let runs = program(terminal);
    let titled_by = if listed == before.listed && !before.titled_by.is_empty() {
        before.titled_by
    } else {
        runs.to_owned()
    };
    let ended = !runs.is_empty() && runs != titled_by && !is_shell(&titled_by);
    let own = status.map(|status| steady(&status.title));
    let title = own.filter(|title| !title.is_empty());
    let title = title.or_else(|| (!ended).then(|| steady(&listed)));
    let title = title.unwrap_or_default();
    let now = terminal.foreground.as_ref().map(|now| now.cwd.as_str());
    let now = now.filter(|folder| !folder.is_empty());
    Facts {
        name: terminal.name.as_deref().map(one_line).unwrap_or_default(),
        title,
        app: status.map(|status| plain(&status.app)).unwrap_or_default(),
        folder: now.map_or(before.folder, str::to_owned),
        confirmed: now.is_some(),
        listed,
        titled_by,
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
