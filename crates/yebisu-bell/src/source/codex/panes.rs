//! Which terminal of Herdr a question stands for. The Herdr source sees the
//! same agent wait and has to stay silent about it, but not about another Codex
//! in the same folder: that one may show something only Herdr can see.
//!
//! When it is not certain which terminal it is, a question stands for one that
//! began to wait when it was asked. To tell one twice is better than silence.

use super::{Context, question::Open};
use crate::{
    herdr::directory::{Seen, Servers},
    source::{AgentKey, herdr::Claims},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};
use tokio::time::Instant;
use yebisu_bell_core::fleet::AgentState;

/// Herdr sees a prompt on the screen at most this long after the server told of
/// it, and so much earlier when the thread could not be joined at once.
const LATER: Duration = Duration::from_millis(2_500);
const EARLIER: Duration = Duration::from_secs(1);

/// A terminal in one state of waiting, by [`Seen::turn`].
type Wait = (AgentKey, u64);

pub(super) struct Panes {
    claims: Claims,
    started: Instant,
    /// Since when each Codex waits; `None` when it did before `started`.
    since: HashMap<Wait, Option<Instant>>,
    /// Where the last question of each thread was. The next one can come before
    /// Herdr has noticed that it is another.
    last: HashMap<String, Wait>,
}

impl Panes {
    pub(super) fn new(context: &Context) -> Self {
        let mut panes = Self {
            claims: context.claims.clone(),
            started: Instant::now(),
            since: HashMap::new(),
            last: HashMap::new(),
        };
        panes.look(&context.directory.subscribe().borrow(), None);
        panes
    }

    /// Notes who waits now; those that did not before do so since `now`.
    pub(super) fn look(&mut self, servers: &Servers, now: Option<Instant>) {
        let waiting = all(servers).filter(|seen| seen.state == AgentState::Waiting);
        let waiting = waiting.map(|seen| {
            let wait = (seen.key.clone(), seen.turn);
            let since = self.since.get(&wait).copied().unwrap_or(now);
            (wait, since)
        });
        self.since = waiting.collect();
    }

    /// The turn of a thread is over.
    pub(super) fn forget(&mut self, thread: &str) {
        self.last.remove(thread);
    }

    /// Claims the terminal of an open question and follows it when its name has
    /// changed: a pane was moved, or its server was replaced. `taken` are those
    /// of other threads. Returns the new name of the one that was named for it.
    pub(super) fn follow(
        &mut self,
        servers: &Servers,
        thread: &str,
        open: &mut Open,
        taken: &HashSet<AgentKey>,
    ) -> Option<AgentKey> {
        let panes = of(servers, thread, &open.folder);
        if panes.is_empty() {
            // Its server may be back in a moment.
            return None;
        }
        let only = match panes.as_slice() {
            [only] if open.agent.is_some() || names(only, thread) => Some(only),
            _ => None,
        };
        let pane = only.or_else(|| self.guess(&panes, thread, open, taken));
        open.claims
            .retain(|claim| pane.is_some_and(|pane| pane.key == *claim.key()));
        if let Some(pane) = pane {
            if open.claims.is_empty() {
                open.claims.push(self.claims.claim(pane.key.clone()));
            }
            self.last
                .insert(thread.to_owned(), (pane.key.clone(), pane.turn));
        }
        let (only, agent) = (only?, open.agent.as_mut()?);
        (only.key != *agent).then(|| {
            agent.clone_from(&only.key);
            agent.clone()
        })
    }

    fn guess<'a>(
        &self,
        panes: &'a [Seen],
        thread: &str,
        open: &mut Open,
        taken: &HashSet<AgentKey>,
    ) -> Option<&'a Seen> {
        if let Some(claim) = open.claims.first() {
            match panes.iter().find(|pane| pane.key == *claim.key()) {
                Some(pane) if open.agent.is_some() => return Some(pane),
                // It has another name now, and whoever that is waits since now.
                None => open.asked = Instant::now(),
                Some(_) => {}
            }
        }
        let free = panes.iter().filter(|pane| !taken.contains(&pane.key));
        let last = self.last.get(thread);
        let still = |pane: &&Seen| {
            let is_last = last.is_some_and(|(key, turn)| (key, *turn) == (&pane.key, pane.turn));
            is_last && pane.state == AgentState::Waiting
        };
        let began = |pane: &'a Seen| {
            let since = self.since.get(&(pane.key.clone(), pane.turn))?;
            let fits = match since {
                Some(since) => *since + EARLIER >= open.asked && *since <= open.asked + LATER,
                None => open.asked <= self.started + LATER,
            };
            fits.then_some((*since, pane))
        };
        free.clone().find(still).or_else(|| {
            let fitting = free.filter_map(began);
            fitting
                .min_by_key(|(since, _)| *since)
                .map(|(_, pane)| pane)
        })
    }
}

/// The terminals of Herdr's servers that may show the thread.
pub(super) fn of(servers: &Servers, thread: &str, folder: &Path) -> Vec<Seen> {
    // Herdr's integration for Codex, where it is installed, names the thread.
    if let Some(seen) = all(servers).find(|seen| names(seen, thread)) {
        return vec![seen.clone()];
    }
    all(servers)
        .filter(|seen| seen.session.is_none() && seen.folder.as_deref() == Some(folder))
        .cloned()
        .collect()
}

pub(super) fn names(seen: &Seen, thread: &str) -> bool {
    seen.session.as_deref() == Some(thread)
}

fn all(servers: &Servers) -> impl Iterator<Item = &Seen> {
    let agents = servers.values().flat_map(|server| &server.agents);
    agents.filter(|seen| seen.name == "codex")
}
