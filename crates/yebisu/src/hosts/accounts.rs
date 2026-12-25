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
//!
//! A link lives on when the keys of its host are changed, so it may reach the
//! machine of the older keys. `since` tells such a link by the trust revision
//! it was dialed at (`host_settings::authority`).
use super::{SavedHosts, Store, routes, settings_file_guard};
use crate::Result;
use herdr_ssh::Pins;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Account {
    user: String,
    /// Type and fingerprint of every pinned key; never empty.
    keys: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Trusted {
    account: Account,
    /// The first trust revision that is known to have these keys.
    since: u64,
    /// The number of an account that is saved under two addresses or more.
    several: Option<usize>,
}

/// Each saved host with a trusted key. The lists ask at every frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Accounts(BTreeMap<String, Trusted>);

fn account(store: &Store, saved: &SavedHosts, target: &str) -> Option<Account> {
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
}

impl Accounts {
    /// Reads the saved hosts and their pins: a worker thread only. A host
    /// whose pins cannot be read, or that has none, is left out.
    pub(crate) fn read(store: &Store) -> Result<Self> {
        // No pin changes between the revision and the pins.
        let _guard = settings_file_guard::lock()?;
        let owner = crate::host_settings::authority::owner();
        let (_, since) = (owner.revisions()).map_err(|_| crate::Error::UntrustedHost)?;
        let saved = store.load_hosts()?;
        let mut hosts = BTreeMap::new();
        let mut addresses = BTreeMap::<Account, usize>::new();
        for target in &saved.targets {
            if let Some(account) = account(store, &saved, target) {
                *addresses.entry(account.clone()).or_default() += 1;
                hosts.insert(target.clone(), account);
            }
        }
        let numbers: BTreeMap<_, _> = (addresses.into_iter())
            .filter(|(_, hosts)| *hosts > 1)
            .enumerate()
            .map(|(number, (account, _))| (account, number))
            .collect();
        let trusted = |account: Account| Trusted {
            several: numbers.get(&account).copied(),
            account,
            since,
        };
        let hosts = hosts.into_iter();
        Ok(Self(hosts.map(|(host, a)| (host, trusted(a))).collect()))
    }

    /// This read after `before`: keys that stayed the same are as old as they
    /// were.
    pub(crate) fn after(mut self, before: &Self) -> Self {
        for (host, now) in &mut self.0 {
            if let Some(then) = before.0.get(host)
                && then.account == now.account
            {
                now.since = then.since;
            }
        }
        self
    }

    /// Whether the account of `host` is saved under another address too, and
    /// a link dialed at the trust revision `dialed` proved one of its keys.
    pub(crate) fn several(&self, host: &str, dialed: Option<u64>) -> bool {
        self.0.get(host).is_some_and(|host| {
            host.several.is_some() && dialed.is_some_and(|dialed| dialed >= host.since)
        })
    }

    /// Whether `a` and `b` are two saved addresses of one account.
    pub(crate) fn same(&self, a: &str, b: &str) -> bool {
        let number = |host: &str| self.0.get(host).and_then(|host| host.several);
        a != b && number(a).is_some() && number(a) == number(b)
    }
}
