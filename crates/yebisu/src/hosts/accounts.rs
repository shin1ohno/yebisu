//! Which saved hosts are one account on one machine (herdr-app#1987): a
//! machine saved under its home and its outside address, for example.
//!
//! What a Herdr says of itself (its core id, its boot id) is only its claim:
//! any host can repeat the id of another. So two saved hosts count as one
//! account only when what this iPad itself holds says so: the person trusted
//! both, both have exactly the same pinned host keys, and both sign in as the
//! same user. A dial succeeds only when the host proves a pinned key, so with
//! equal pins each host can already stand in for the other. The user must be
//! equal because another account of the same machine has the same host key.
use super::{SavedHosts, Store, routes};
use herdr_ssh::Pins;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Account {
    user: String,
    /// Type and fingerprint of every pinned key; never empty.
    keys: BTreeSet<String>,
}

/// The account of each saved host that has a trusted key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Accounts(BTreeMap<String, Account>);

impl Accounts {
    /// Reads the pins of `saved`: a worker thread only. A host whose pins
    /// cannot be read, or that has none, is left out.
    pub(crate) fn read(store: &Store, saved: &SavedHosts) -> Self {
        let account = |target: &String| {
            let user = super::parse(target).ok()?.user;
            let pins = store.pins_named(&routes::pin_name(saved, target).ok()?);
            let Ok(Pins::Keys(keys)) = pins else {
                return None;
            };
            let keys = keys
                .iter()
                .map(|key| format!("{} {}", key.algorithm(), key.fingerprint()))
                .collect::<BTreeSet<_>>();
            (!keys.is_empty()).then(|| (target.clone(), Account { user, keys }))
        };
        Self(saved.targets.iter().filter_map(account).collect())
    }

    /// Whether `a` and `b` are two saved addresses of one account.
    pub(crate) fn same(&self, a: &str, b: &str) -> bool {
        a != b
            && self
                .0
                .get(a)
                .is_some_and(|account| self.0.get(b) == Some(account))
    }
}
