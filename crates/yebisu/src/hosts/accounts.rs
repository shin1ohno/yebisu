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

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Account {
    user: String,
    /// Type and fingerprint of every pinned key; never empty.
    keys: BTreeSet<String>,
}

/// The accounts saved under two addresses or more: each of those saved hosts,
/// with the number of its account. The lists ask at every frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Accounts(BTreeMap<String, usize>);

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
            (!keys.is_empty()).then_some(Account { user, keys })
        };
        let mut addresses = BTreeMap::<Account, BTreeSet<&String>>::new();
        for target in &saved.targets {
            if let Some(account) = account(target) {
                addresses.entry(account).or_default().insert(target);
            }
        }
        let several = addresses.into_values().filter(|hosts| hosts.len() > 1);
        let numbered = several.enumerate();
        Self(
            numbered
                .flat_map(|(number, hosts)| hosts.into_iter().map(move |h| (h.clone(), number)))
                .collect(),
        )
    }

    /// Whether the account of `host` is saved under another address too.
    pub(crate) fn several(&self, host: &str) -> bool {
        self.0.contains_key(host)
    }

    /// Whether `a` and `b` are two saved addresses of one account.
    pub(crate) fn same(&self, a: &str, b: &str) -> bool {
        a != b
            && self
                .0
                .get(a)
                .is_some_and(|number| self.0.get(b) == Some(number))
    }
}
