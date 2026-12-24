//! Hosts whose Herdr 2 this iPad never starts (herdr-app#2076). `hc connect`
//! starts a server that is absent, so for such a host every dial first asks,
//! by the discovery poll's read-only query, whether the space's server
//! answers, and is refused when it does not. Off for every host by default.
//!
//! The choice lives in its own file beside the hosts file. It fails closed: a
//! file that cannot be read counts as on, so a damaged choice never starts a
//! server. A server that stops between the answer and the connection is still
//! started by `hc connect`; only an option of `hc` could close that gap.
use crate::{Error, Result};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{Read as _, Write as _},
    path::Path,
    sync::{Mutex, PoisonError},
};

const FILE: &str = "yebisu-running-only.json";
const PENDING: &str = "yebisu-running-only.pending";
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

/// Whether `host` takes only a running Herdr 2.
pub(crate) fn is_on(root: &Path, host: &str) -> bool {
    load(root).map_or_else(
        |error| {
            tracing::warn!(%error, "no Herdr 2 server is started");
            true
        },
        |hosts| hosts.contains(host),
    )
}

/// Turns the choice for `host` on or off. A file that cannot be read is not
/// replaced: that would turn the choice off for the hosts it held.
pub(crate) fn set(root: &Path, host: &str, on: bool) -> Result<()> {
    let _held = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut hosts = load(root)?;
    let changed = if on {
        hosts.insert(host.to_owned())
    } else {
        hosts.remove(host)
    };
    if !changed {
        return Ok(());
    }
    fs::create_dir_all(root)?;
    let pending = root.join(PENDING);
    let mut file = fs::File::create(&pending)?;
    file.write_all(json!({"version": 1, "hosts": hosts}).to_string().as_bytes())?;
    file.sync_all()?;
    fs::rename(&pending, root.join(FILE))?;
    fs::File::open(root)?.sync_all()?;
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
