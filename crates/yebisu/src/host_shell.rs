//! The shell each saved host's new Herdr 2 terminals start (herdr-app
//! #2000), as a path on that host. No secret: it is kept in a file of the
//! iPad. Reading and writing block, so nothing here runs on the UI thread. A
//! file that cannot be read means no choice, and is not written over.
use crate::{Error, Result};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

const FILE: &str = "yebisu-shells.json";
const PENDING: &str = "yebisu-shells.pending";
const MAX_FILE: u64 = 64 * 1024;

type Shells = BTreeMap<String, String>;

/// What the file holds, once it was read.
static KNOWN: Mutex<Option<Shells>> = Mutex::new(None);

fn known() -> MutexGuard<'static, Option<Shells>> {
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn root() -> Option<PathBuf> {
    #[cfg(not(target_os = "ios"))]
    return None;
    #[cfg(target_os = "ios")]
    sheprd_client::local_path::state_dir()
}

fn unreadable() -> Error {
    Error::Settings("The shells chosen for hosts could not be read".into())
}

fn load(root: &Path) -> Result<Shells> {
    let file = match std::fs::File::open(root.join(FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Shells::new()),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| unreadable())?;
    let shells = value["shells"]
        .as_object()
        .filter(|_| value["version"] == 1);
    let shells = shells.ok_or_else(unreadable)?.iter();
    let shells = shells.filter_map(|(host, path)| {
        let path = path.as_str().filter(|path| path.starts_with('/'))?;
        Some((host.clone(), path.to_owned()))
    });
    Ok(shells.collect())
}

fn save(root: &Path, shells: &Shells) -> Result<()> {
    let bytes = json!({"version": 1, "shells": shells}).to_string();
    let written = crate::persist::write_atomic(root, FILE, PENDING, bytes.as_bytes());
    Ok(written?)
}

/// Fills `known` from the file the first time.
fn read<'a>(known: &'a mut Option<Shells>, root: Option<&Path>) -> Result<&'a mut Shells> {
    if known.is_none() {
        *known = Some(root.map_or_else(|| Ok(Shells::new()), load)?);
    }
    known.as_mut().ok_or_else(unreadable)
}

/// The path chosen for `host`; empty for the host's own shell.
pub(crate) fn of(host: &str) -> Result<String> {
    let mut known = known();
    let shells = read(&mut known, root().as_deref())?;
    Ok(shells.get(host).cloned().unwrap_or_default())
}

/// Keeps `path` for `host`; an empty one is no choice any more.
pub(crate) fn choose(host: &str, path: &str) -> Result<()> {
    choose_in(&mut known(), root().as_deref(), host, path)
}

fn choose_in(
    known: &mut Option<Shells>,
    root: Option<&Path>,
    host: &str,
    path: &str,
) -> Result<()> {
    let shells = read(known, root)?;
    let mut next = shells.clone();
    if path.is_empty() {
        next.remove(host);
    } else {
        next.insert(host.to_owned(), path.to_owned());
    }
    if next == *shells {
        return Ok(());
    }
    if let Some(root) = root {
        save(root, &next)?;
    }
    *shells = next;
    Ok(())
}

/// A host's choice goes with the host, once it is deleted.
pub(crate) fn forget_deleted(result: &Result<crate::setup::Reply>) {
    if let Ok(crate::setup::Reply::Deleted(_, host)) = result {
        forget(host);
    }
}

/// `host` is not saved any more.
pub(crate) fn forget(host: &str) {
    if let Err(error) = choose(host, "") {
        tracing::warn!(%error, "the shell of a deleted host stays in its file");
    }
}

#[cfg(test)]
#[path = "host_shell_tests.rs"]
mod tests;
