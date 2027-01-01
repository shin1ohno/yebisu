//! The prepared host of the visit (`scripts/device_check/host.sh`): a throw-away
//! Herdr 1 and a throw-away Herdr 2 on a machine of the owner's, which yebisu saves
//! and dials like any other host. The Mac puts `host.json` with their addresses
//! beside the sessions; the record names them `x1` and `x2` and never by address.
use crate::shell::HerdrKind;
use serde_json::Value;
use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

/// Beside the sessions, in the directory of all of them.
pub(super) const FILE: &str = "host.json";
/// What the record calls the two ends.
const NAMES: [&str; 2] = ["x1", "x2"];

/// What `host.sh` says of itself. Nothing of it is ever recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Prepared {
    /// `user@address:port` of each, as the form takes it.
    pub(super) x1: String,
    pub(super) x2: String,
    /// The host keys' fingerprints, as `ssh-keygen -lf` writes them.
    pub(super) x1_key: String,
    pub(super) x2_key: String,
    /// The file that `host.path` asks for.
    pub(super) path: String,
}

impl Prepared {
    fn parse(text: &str) -> Option<Self> {
        let read: Value = serde_json::from_str(text).ok()?;
        let part = |name: &str| read[name].as_str().map(str::to_owned);
        Some(Self {
            x1: part("x1")?,
            x2: part("x2")?,
            x1_key: part("x1_key")?,
            x2_key: part("x2_key")?,
            path: part("path")?,
        })
    }
}

static HOST: Mutex<Option<Prepared>> = Mutex::new(None);

fn host() -> MutexGuard<'static, Option<Prepared>> {
    HOST.lock().unwrap_or_else(PoisonError::into_inner)
}

/// All of it, for the checks that compare what yebisu saved.
pub(super) fn known() -> Option<Prepared> {
    // Tests share the process, and each has hosts of its own.
    #[cfg(test)]
    if let Some(pretended) = tests::pretended() {
        return Some(pretended);
    }
    host().clone()
}

/// Reads the file, which most sessions do not have. Not for the UI thread.
pub(super) fn load(sessions: &Path) {
    let read = std::fs::read_to_string(sessions.join(FILE));
    let found = read.ok().and_then(|text| {
        let parsed = Prepared::parse(&text);
        if parsed.is_none() {
            // The file holds addresses, so the log gets no more than this.
            tracing::warn!("the prepared host's file cannot be read");
        }
        parsed
    });
    let found = found.filter(|found| !found.x1.is_empty() && found.x1 != found.x2);
    if found.is_some() {
        *host() = found;
    }
}

/// What the record calls `address`, if it is one of the two.
pub(super) fn name(address: &str) -> Option<&'static str> {
    let host = known()?;
    [&host.x1, &host.x2]
        .into_iter()
        .zip(NAMES)
        .find(|(known, _)| !address.is_empty() && *known == address)
        .map(|(_, name)| name)
}

/// The Herdr behind `x1` or `x2`, and `None` for any other name.
pub(super) fn kind(name: &str) -> Option<HerdrKind> {
    match name {
        "x1" => Some(HerdrKind::Herdr1),
        "x2" => Some(HerdrKind::Herdr2),
        _ => None,
    }
}

/// The address of `x1` or `x2`, for a field of the app. Never for the record.
pub(super) fn address(name: &str) -> Option<String> {
    let host = known()?;
    match name {
        "x1" => Some(host.x1),
        "x2" => Some(host.x2),
        _ => None,
    }
}

/// What no event may say of the prepared host: its addresses, and who signs in there.
pub(super) fn names() -> Vec<String> {
    let Some(host) = known() else {
        return Vec::new();
    };
    let addresses = [host.x1, host.x2];
    let addresses = addresses.iter().filter(|address| !address.is_empty());
    addresses
        .flat_map(|address| {
            let (user, host) = address.split_once('@').unwrap_or(("", address));
            let machine = host.rsplit_once(':').map_or(host, |(machine, _)| machine);
            [address, user, machine].map(str::to_lowercase)
        })
        .filter(|name| name.chars().count() > 2)
        .collect()
}

/// What the record calls a host of the session: one in the app or a prepared one.
pub(super) fn named(address: &str) -> Option<&str> {
    super::practice::name(address).or_else(|| name(address))
}

#[cfg(test)]
#[path = "prepared_tests.rs"]
pub(crate) mod tests;
