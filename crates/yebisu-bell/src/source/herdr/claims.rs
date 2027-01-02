use crate::source::AgentKey;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::watch;

/// What other sources ask for.
#[derive(Clone, Debug, Default)]
pub(super) struct Counts {
    /// How many questions there are for each agent.
    agents: HashMap<AgentKey, u32>,
    /// Claimed terminals that are gone from their server's list and may be on it
    /// under another name.
    searches: u32,
}

impl Counts {
    pub(super) fn has(&self, key: &AgentKey) -> bool {
        self.agents.contains_key(key)
    }

    pub(super) fn is_searching(&self) -> bool {
        self.searches > 0
    }
}

/// The agents that another source asks for. While one is claimed, the Herdr
/// source does not ask for it, and takes back what it asked before.
#[derive(Clone, Debug)]
pub struct Claims(Arc<watch::Sender<Arc<Counts>>>);

impl Default for Claims {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(Arc::default())))
    }
}

impl Claims {
    fn change(&self, change: impl FnOnce(&mut Counts)) {
        self.0.send_modify(|counts| change(Arc::make_mut(counts)));
    }

    /// Claims `key` until the returned value is dropped. Claim before the
    /// question is reported, and keep it for as long as the question is open.
    #[must_use = "the claim ends when it is dropped"]
    pub fn claim(&self, key: AgentKey) -> Claim {
        self.change(|counts| *counts.agents.entry(key.clone()).or_default() += 1);
        Claim {
            claims: self.clone(),
            key,
        }
    }

    /// Says that a claimed terminal is being looked for, until the returned value
    /// is dropped. An agent that turns up meanwhile may be the one in it.
    #[must_use = "the search ends when it is dropped"]
    pub fn search(&self) -> Search {
        self.change(|counts| counts.searches += 1);
        Search(self.clone())
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<Arc<Counts>> {
        self.0.subscribe()
    }
}

/// One claimed question.
#[derive(Debug)]
pub struct Claim {
    claims: Claims,
    key: AgentKey,
}

impl Claim {
    pub fn key(&self) -> &AgentKey {
        &self.key
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.claims.change(|counts| {
            if let Some(count) = counts.agents.get_mut(&self.key) {
                *count -= 1;
                if *count == 0 {
                    counts.agents.remove(&self.key);
                }
            }
        });
    }
}

/// One terminal that is being looked for.
#[derive(Debug)]
pub struct Search(Claims);

impl Drop for Search {
    fn drop(&mut self) {
        self.0
            .change(|counts| counts.searches = counts.searches.saturating_sub(1));
    }
}
