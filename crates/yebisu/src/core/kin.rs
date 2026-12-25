//! What one `core.list` says about each terminal beside its status: which
//! terminal started it, its name, title, program and folder, and its size.
//! The sidebar nests helpers by it and search finds every terminal by it.
//!
//! All of it comes from the host, so it is data: one line, bounded, and a
//! parent only counts when it names a terminal of the same list.
use super::{
    facts::Count,
    other_machine,
    running::agents::{given_name, seen},
};
use crate::shell::{herdr2_frame::session::one_line, sidebar::agent_icon::AgentIcon};
use sheprd_core_client::wire::{Terminal, TerminalState};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use yebisu_parity::family::{KnownMachine, MAX_DEPTH, normalise_parent};

/// The most terminals of one list that are described; more stay listed by
/// their status alone.
const TERMINALS: usize = 4096;

/// One terminal of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fact {
    /// The address, in the same list, of the terminal that started this one,
    /// or of the nearest one above it when that has ended (`adopt`).
    pub(crate) parent: Option<String>,
    /// An agent runs in it now: it has a row in AGENTS.
    pub(crate) agent: bool,
    /// The name a person or a script gave it (`agents::given_name`).
    pub(crate) name: String,
    /// The title its program set, without the symbols an agent puts first.
    pub(crate) title: String,
    /// What runs in it now, else what it was started with (`facts.rs`).
    pub(crate) program: String,
    /// The folder that program works in.
    pub(crate) folder: String,
    /// A count its labels ask to show beside it.
    pub(crate) count: Option<Count>,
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
    let folder = running
        .map(|running| running.cwd.as_str())
        .filter(|cwd| !cwd.is_empty())
        .unwrap_or(&terminal.cwd);
    Fact {
        parent,
        agent: seen(terminal).status.is_some(),
        name: given_name(terminal).unwrap_or_default(),
        title: without_symbols(&one_line(terminal.title.as_deref().unwrap_or_default())),
        program: super::facts::program(terminal).unwrap_or_default(),
        count: super::facts::count(&terminal.labels),
        folder: one_line(folder),
        cols: terminal.cols,
        rows: terminal.rows,
    }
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

impl Fact {
    /// The title when it says what the terminal does: not only its program's
    /// name, a folder, or the `user@host: folder` a shell sets.
    pub(crate) fn task(&self, app: &str) -> Option<&str> {
        let title = self.title.as_str();
        let same = |name: &str| {
            let plain = |text: &str| text.to_lowercase().replace([' ', '_'], "-");
            !name.is_empty() && plain(title) == plain(name)
        };
        let known = AgentIcon::of_program(&title.replace(' ', "-")).is_some();
        let shell = title
            .split_once(':')
            .is_some_and(|(who, _)| who.contains('@') && !who.contains(' '));
        (!title.is_empty()
            && !title.starts_with(['/', '~'])
            && !shell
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

/// Gives each helper in `next` whose parent ended since `before`, the list
/// ahead of it, to the nearest one above that still runs. The core goes on
/// naming the ended one, so what was found out stays from list to list.
pub(super) fn adopt(before: &Facts, next: &mut Facts) {
    let live = next.keys().cloned().collect::<BTreeSet<_>>();
    for (address, fact) in next {
        let Some(named) = fact.parent.take() else {
            continue;
        };
        let known = before.get(address).and_then(|was| was.parent.clone());
        let mut parent = if live.contains(&named) {
            named
        } else {
            known.unwrap_or(named)
        };
        for _ in 0..MAX_DEPTH {
            if live.contains(&parent) {
                break;
            }
            let Some(above) = before.get(&parent).and_then(|ended| ended.parent.clone()) else {
                break;
            };
            parent = above;
        }
        fact.parent = Some(parent);
    }
}

/// Whether `address` works for another agent, which then hears of its finish:
/// a live agent stands above it, however many shells are between. A parent
/// that has ended, or a shell alone, hears nothing.
pub(crate) fn is_helper(facts: &Facts, address: &str) -> bool {
    let mut above = leaders(facts, address).into_iter();
    above.any(|parent| facts.get(parent).is_some_and(|fact| fact.agent))
}

/// The terminals `address` works for: `above`, but none when they run in a
/// circle, where nobody leads.
pub(crate) fn leaders<'a>(facts: &'a Facts, address: &str) -> Vec<&'a str> {
    let found = above(facts, address);
    let next = found
        .last()
        .and_then(|last| facts.get(*last)?.parent.as_deref());
    let circle = next.is_some_and(|next| next == address || found.contains(&next));
    if circle { Vec::new() } else { found }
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
