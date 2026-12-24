use crate::source::AgentKey;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::watch;

/// How many questions other sources ask for each agent.
pub(super) type Counts = Arc<HashMap<AgentKey, u32>>;

/// The agents that another source asks for. While one is claimed, the Herdr
/// source does not ask for it, and takes back what it asked before.
#[derive(Clone, Debug)]
pub struct Claims(Arc<watch::Sender<Counts>>);

impl Default for Claims {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(Counts::default())))
    }
}

impl Claims {
    /// Claims `key` until the returned value is dropped. Claim before the
    /// question is reported, and keep it for as long as the question is open.
    #[must_use = "the claim ends when it is dropped"]
    pub fn claim(&self, key: AgentKey) -> Claim {
        self.0
            .send_modify(|counts| *Arc::make_mut(counts).entry(key.clone()).or_default() += 1);
        Claim {
            claims: self.clone(),
            key,
        }
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<Counts> {
        self.0.subscribe()
    }
}

/// One claimed question.
#[derive(Debug)]
pub struct Claim {
    claims: Claims,
    key: AgentKey,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.claims.0.send_modify(|counts| {
            let counts = Arc::make_mut(counts);
            if let Some(count) = counts.get_mut(&self.key) {
                *count -= 1;
                if *count == 0 {
                    counts.remove(&self.key);
                }
            }
        });
    }
}
