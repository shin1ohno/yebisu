//! What one `core.list` says about each terminal beside its status: which
//! terminal started it, its name, title, program and folder, and its size.
//! The sidebar nests helpers by it and search finds every terminal by it.
//!
//! All of it comes from the host, so it is data: one line, bounded, and a
//! parent only counts when it names a terminal of the same list.
use super::other_machine;
use crate::shell::{herdr2_frame::session::one_line, sidebar::agent_icon::AgentIcon};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{collections::BTreeMap, sync::Arc};
use yebisu_parity::family::{KnownMachine, MAX_DEPTH, normalise_parent};

/// The most terminals of one list that are described; more stay listed by
/// their status alone.
const TERMINALS: usize = 4096;

/// One terminal of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fact {
    /// The address, in the same list, of the terminal that started this one.
    pub(crate) parent: Option<String>,
    /// The name a person or a script gave it.
    pub(crate) name: String,
    /// The title its program set, without the symbols an agent puts first.
    pub(crate) title: String,
    /// What runs in it now, else what it was started with.
    pub(crate) program: String,
    /// The folder that program works in.
    pub(crate) folder: String,
    /// Its size on the host, in cells; 0 when the host does not say.
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

/// The facts of one list by address.
pub(crate) type Facts = BTreeMap<String, Fact>;

/// The facts of each session of a host by the session's name.
pub(crate) type SessionFacts = BTreeMap<String, Arc<Facts>>;

/// The facts of the terminals of `terminals`, one list of the core whose id
/// and name are `own`. A finished terminal has none.
pub(crate) fn facts(terminals: &[Terminal], own: (&str, &str)) -> Facts {
    // The machines this core added are the ones its addresses name.
    let mut names = terminals
        .iter()
        .filter_map(|terminal| Some(other_machine(&terminal.address)?.0))
        .collect::<Vec<_>>();
    names.sort_unstable();
    names.dedup();
    let machines = names
        .into_iter()
        .map(|name| KnownMachine {
            id: name,
            name,
            host: name,
        })
        .collect::<Vec<_>>();
    terminals
        .iter()
        .filter(|terminal| terminal.state != TerminalState::Finished)
        .take(TERMINALS)
        .map(|terminal| {
            let parent = terminal
                .parent
                .as_deref()
                .and_then(|parent| normalise_parent(parent, own, &machines))
                .filter(|parent| *parent != terminal.address);
            (terminal.address.clone(), fact(terminal, parent))
        })
        .collect()
}

fn fact(terminal: &Terminal, parent: Option<String>) -> Fact {
    let running = terminal.foreground.as_ref();
    let program = running
        .map(|running| running.name.as_str())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| terminal.argv.first().map(String::as_str))
        .unwrap_or_default();
    let folder = running
        .map(|running| running.cwd.as_str())
        .filter(|cwd| !cwd.is_empty())
        .unwrap_or(&terminal.cwd);
    Fact {
        parent,
        name: one_line(terminal.name.as_deref().unwrap_or_default()),
        title: without_symbols(&one_line(terminal.title.as_deref().unwrap_or_default())),
        program: program_name(&one_line(program)),
        folder: one_line(folder),
        cols: terminal.cols,
        rows: terminal.rows,
    }
}

/// `/opt/homebrew/bin/zsh` and a login shell's `-zsh` are both `zsh`.
fn program_name(program: &str) -> String {
    program
        .rsplit('/')
        .next()
        .unwrap_or(program)
        .trim_start_matches('-')
        .to_owned()
}

/// A title without the state symbols an agent puts first (`✳ Fix login`).
/// Their spinner changes many times a second, and it says nothing.
fn without_symbols(title: &str) -> String {
    let mut rest = title;
    while let Some((first, after)) = rest.split_once(' ')
        && !first.is_empty()
        && first.chars().all(|c| !c.is_ascii() && !c.is_alphanumeric())
    {
        rest = after.trim_start();
    }
    rest.to_owned()
}

/// Whether `title` is the `user@host: folder` a shell sets at its prompt.
pub(super) fn at_prompt(title: &str) -> bool {
    let who = title.split_once(':').map(|(who, _)| who);
    who.is_some_and(|who| who.contains('@') && !who.contains(' '))
}

impl Fact {
    /// The title when it says what the terminal does: not only its program's
    /// name, a folder, or the `user@host: folder` a shell sets.
    pub(crate) fn task(&self, app: &str) -> Option<&str> {
        let title = self.title.as_str();
        let same = |name: &str| {
            let plain = |text: &str| text.to_lowercase().replace([' ', '_'], "-");
            !name.is_empty() && plain(title) == plain(name)
        };
        let known = AgentIcon::from_app(Some(&title.replace(' ', "-"))) != AgentIcon::Generic;
        (!title.is_empty()
            && !title.starts_with(['/', '~'])
            && !at_prompt(title)
            && !known
            && !same(app)
            && !same(&self.program))
        .then_some(title)
    }
}

/// The parents of `address`, the nearest first: bounded, and none twice.
pub(crate) fn above<'a>(facts: &'a Facts, address: &str) -> Vec<&'a str> {
    let mut found: Vec<&str> = Vec::new();
    let mut at = facts.get(address).and_then(|fact| fact.parent.as_deref());
    while let Some(parent) = at {
        if found.len() == MAX_DEPTH || parent == address || found.contains(&parent) {
            break;
        }
        found.push(parent);
        at = facts.get(parent).and_then(|fact| fact.parent.as_deref());
    }
    found
}

impl super::Session {
    /// What the last lists say of the terminals of this session and of the
    /// host's other spaces, by the space's name.
    pub(crate) fn facts(&self) -> SessionFacts {
        let mut facts = self
            .sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .discovery
            .facts
            .clone();
        facts.insert(self.name.clone(), self.statuses.facts());
        facts
    }
}

#[cfg(test)]
#[path = "kin_tests.rs"]
mod tests;
