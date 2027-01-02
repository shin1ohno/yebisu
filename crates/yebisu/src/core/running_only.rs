//! Hosts whose Herdr 2 this iPad never starts (herdr-app#2076). `hc connect`
//! starts a server that is absent, so for such a host every dial first asks,
//! by the discovery poll's read-only query, whether the space's server
//! answers, and is refused when it does not. Off for every host by default.
//!
//! The choice lives in its own file beside the hosts file. It fails closed: a
//! file that cannot be read counts as on, so a damaged choice never starts a
//! server; a tap in Edit host repairs it ([`choose`]). A server that stops between
//! the answer and the connection is still started by `hc connect`, as is one that
//! the dial looks for elsewhere because the login shell answered only one of the
//! two (`remote_env.rs`); only an option of `hc` could close that gap.
use crate::{Error, Result, hosts::Store};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::Read as _,
    path::Path,
    sync::{Mutex, PoisonError},
};

const FILE: &str = "yebisu-running-only.json";
const PENDING: &str = "yebisu-running-only.pending";
/// A damaged list, kept beside the new one.
const DAMAGED: &str = "yebisu-running-only.damaged";
/// The toggle's name in Edit host.
pub(crate) const LABEL: &str = "Connect only to a running Herdr 2";
const MAX_FILE_BYTES: u64 = 128 * 1024;

/// Two sheets, or a sheet and a delete, may change the file.
static CHANGE: Mutex<()> = Mutex::new(());

fn load(root: &Path) -> Result<BTreeSet<String>> {
    let invalid = || Error::Settings("the list of hosts to never start is not readable".into());
    let file = match fs::File::open(root.join(FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if value["version"] != 1 {
        return Err(invalid());
    }
    value["hosts"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|host| host.as_str().map(str::to_owned).ok_or_else(invalid))
        .collect()
}

/// What Edit host shows for a host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) on: bool,
    /// The list is damaged, so every host counts as on.
    pub(crate) damaged: bool,
}

pub(crate) fn choice(root: &Path, host: &str) -> Choice {
    match load(root) {
        Ok(hosts) => Choice {
            on: hosts.contains(host),
            damaged: false,
        },
        Err(error) => {
            tracing::warn!(%error, "no Herdr 2 server is started");
            Choice {
                on: true,
                damaged: is_damage(&error),
            }
        }
    }
}

/// Whether `host` takes only a running Herdr 2.
pub(crate) fn is_on(root: &Path, host: &str) -> bool {
    choice(root, host).on
}

/// The list was read and is not one; any other failure may pass.
fn is_damage(error: &Error) -> bool {
    matches!(error, Error::Settings(_))
}

/// As [`set`], for the person's own tap in Edit host: it also repairs a
/// damaged list. Which hosts that held is not known, so every other saved host
/// is on in the new one. The damaged file stays in place until the new one
/// replaces it: with no list, every host would be off.
pub(crate) fn choose(root: &Path, host: &str, on: bool) -> Result<()> {
    let _held = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    match load(root) {
        Err(error) if is_damage(&error) => {
            let store = Store {
                root: root.to_owned(),
            };
            let mut hosts: BTreeSet<_> = store.load_hosts()?.targets.into_iter().collect();
            fs::copy(root.join(FILE), root.join(DAMAGED))?;
            if on {
                hosts.insert(host.to_owned());
            } else {
                hosts.remove(host);
            }
            save(root, &hosts)
        }
        loaded => change(root, loaded?, host, on),
    }
}

/// Turns the choice for `host` on or off. A file that cannot be read is not
/// replaced: that would turn the choice off for the hosts it held.
pub(crate) fn set(root: &Path, host: &str, on: bool) -> Result<()> {
    let _held = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    change(root, load(root)?, host, on)
}

fn change(root: &Path, mut hosts: BTreeSet<String>, host: &str, on: bool) -> Result<()> {
    let changed = if on {
        hosts.insert(host.to_owned())
    } else {
        hosts.remove(host)
    };
    if !changed {
        return Ok(());
    }
    save(root, &hosts)
}

fn save(root: &Path, hosts: &BTreeSet<String>) -> Result<()> {
    let text = json!({"version": 1, "hosts": hosts}).to_string();
    crate::persist::write_atomic(root, FILE, PENDING, text.as_bytes())?;
    Ok(())
}

/// Refuses `session` on a host that takes only a running Herdr 2, unless
/// `probe` says that its server answers. Any other host is not asked.
fn check(
    root: &Path,
    host: &str,
    session: &str,
    probe: impl FnOnce(&str) -> Result<BTreeSet<String>>,
) -> Result<()> {
    if !is_on(root, host) || probe(host)?.contains(session) {
        return Ok(());
    }
    Err(Error::SpaceNotRunning {
        space: session.to_owned(),
        host: host.to_owned(),
    })
}

/// The check before every Herdr 2 dial; on the dial's own thread.
pub(crate) fn admit(host: &str, session: &str) -> Result<()> {
    // The demo runs inside the app: nothing is started for it.
    if crate::shell::demo::is(host) {
        return Ok(());
    }
    #[cfg(test)]
    {
        match fake::of(host) {
            Some((root, probe)) => check(&root, host, session, |host| probe(host)),
            None => Ok(()),
        }
    }
    #[cfg(all(target_os = "ios", not(test)))]
    {
        check(
            &crate::setup::store()?.root,
            host,
            session,
            super::probe_running_spaces,
        )
    }
    #[cfg(not(any(target_os = "ios", test)))]
    {
        let _ = (host, session);
        Ok(())
    }
}

/// A host test's container and answers, by host; dials run on other threads.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

    type SpaceProbe = dyn Fn(&str) -> Result<BTreeSet<String>> + Send + Sync;
    type Hosts = BTreeMap<String, (PathBuf, Arc<SpaceProbe>)>;
    static HOSTS: Mutex<Hosts> = Mutex::new(BTreeMap::new());

    pub(crate) fn answer(host: &str, root: PathBuf, probe: Arc<SpaceProbe>) {
        let mut hosts = HOSTS.lock().unwrap_or_else(PoisonError::into_inner);
        hosts.insert(host.to_owned(), (root, probe));
    }

    pub(super) fn of(host: &str) -> Option<(PathBuf, Arc<SpaceProbe>)> {
        let hosts = HOSTS.lock().unwrap_or_else(PoisonError::into_inner);
        hosts.get(host).cloned()
    }
}

#[cfg(test)]
#[path = "running_only_tests.rs"]
mod tests;
