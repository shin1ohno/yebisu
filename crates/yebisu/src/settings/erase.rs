//! Settings › Hosts and keys › Erase keys and hosts (#269): what this iPad
//! holds for its hosts goes before the app is deleted or handed on. iPadOS
//! keeps a Keychain item when it deletes an app, so the device key would
//! otherwise stay.
//!
//! Each host goes through `Store::delete_everywhere`, a jump after the hosts
//! it carries; the key goes last. A step that fails leaves the others done and is named.
//! What the hosts hold stays: this iPad cannot reach their authorized_keys.
use super::key_ops::{Failure, Provider};
use crate::hosts::{SavedHosts, Store};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The files beside the saved hosts that name one: each by its name up to the
/// first dot, so its pending file and the copies kept of an unreadable one go
/// with it. Deleting one host takes its entries out of those that can be
/// read; with no host left they say nothing, and go whole. The approvals of a
/// host's settings file have a guard of their own: `Store::delete` takes them.
const NAMES_HOSTS: [&str; 9] = [
    // keep-sorted start
    "yebisu-agent-pins",
    "yebisu-connections",
    "yebisu-et",
    "yebisu-hidden-spaces",
    "yebisu-inbox-read",
    "yebisu-running-only",
    "yebisu-shells",
    "yebisu-space-groups",
    "yebisu-terminals",
    // keep-sorted end
];

/// What an erase did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    /// The hosts forgotten; each still lists this iPad's public key.
    pub(crate) erased: Vec<String>,
    /// The hosts still saved, with the reason.
    pub(crate) kept: Vec<(String, String)>,
    /// Files that may still name a host, with the reason.
    pub(crate) left: Vec<(String, String)>,
    pub(crate) key: Result<(), Failure>,
}

impl Report {
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(match self.key {
            Ok(()) => "This iPad's key is erased. Connecting, or opening this page again, makes a new one.".to_owned(),
            Err(reason) => format!("This iPad's key is still here ({reason:?}). Try again."),
        });
        lines.extend(
            self.kept
                .iter()
                .map(|(host, reason)| format!("{host} is still saved: {reason}")),
        );
        lines.extend(
            self.left
                .iter()
                .map(|(file, reason)| format!("{file} is still here: {reason}")),
        );
        if !self.erased.is_empty() {
            lines.push(format!(
                "Forgotten: {}. Each still lists this iPad's old public key in ~/.ssh/authorized_keys. Remove it there.",
                self.erased.join(", ")
            ));
        }
        lines
    }
}

/// Removes the files of `NAMES_HOSTS` and returns those that stay.
fn forget_files(root: &Path) -> Vec<(String, String)> {
    let files = match std::fs::read_dir(root) {
        Ok(files) => files,
        Err(error) if error.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(error) => return vec![("The list of files".to_owned(), error.to_string())],
    };
    let mut left = Vec::new();
    for file in files {
        let name = match file {
            Ok(file) => file.file_name().to_string_lossy().into_owned(),
            Err(error) => {
                left.push(("A file".to_owned(), error.to_string()));
                continue;
            }
        };
        let stem = name.split('.').next().unwrap_or_default();
        if !NAMES_HOSTS.contains(&stem) {
            continue;
        }
        match std::fs::remove_file(root.join(&name)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                left.push((name, error.to_string()));
            }
            _ => {}
        }
    }
    left
}

/// Runs on a worker: the files and the Keychain both block.
pub(crate) fn erase(
    store: &Store,
    layouts: Option<&Path>,
    provider: &dyn Provider,
) -> crate::Result<(SavedHosts, Report)> {
    let mut saved = store.load_hosts()?;
    let (mut erased, mut kept) = (Vec::new(), Vec::new());
    // A jump is refused while a host that uses it is saved: go round again
    // as long as a round forgets something.
    loop {
        kept.clear();
        let before = erased.len();
        for host in saved.targets.clone() {
            match store.delete_everywhere(&host, layouts) {
                Ok(left) => {
                    saved = left;
                    // Kept in memory and in the Keychain, not only in files.
                    crate::host_shell::forget(&host);
                    crate::host_env::forget(&host);
                    erased.push(host);
                }
                Err(error) => kept.push((host, error.to_string())),
            }
        }
        if kept.is_empty() || erased.len() == before {
            break;
        }
    }
    // With a host left, they are still that host's.
    let left = if kept.is_empty() {
        forget_files(&store.root)
    } else {
        Vec::new()
    };
    let key = provider.erase();
    // With a host left, the memory names it for the next key's notice.
    if key.is_ok() && kept.is_empty() {
        super::key_memory::forget(&store.root);
    }
    Ok((
        saved,
        Report {
            erased,
            kept,
            left,
            key,
        },
    ))
}

/// `erase`, unless the file saves a host that `named`, the question's list,
/// does not have: the list may have failed to load, or changed since. Returns
/// what is saved now and what to say.
pub(crate) fn erase_named(
    store: &Store,
    named: &[String],
    layouts: Option<&Path>,
    provider: &dyn Provider,
) -> crate::Result<(SavedHosts, Vec<String>)> {
    let saved = store.load_hosts()?;
    let unnamed: Vec<_> = saved
        .targets
        .iter()
        .filter(|host| !named.contains(host))
        .map(String::as_str)
        .collect();
    if !unnamed.is_empty() {
        let line = format!(
            "Nothing was erased: {} is saved too. Ask again to erase every host.",
            unnamed.join(", ")
        );
        return Ok((saved, vec![line]));
    }
    let (saved, report) = erase(store, layouts, provider)?;
    Ok((saved, report.lines()))
}

/// The page's part: asked, running, or what came of it.
#[derive(Debug, Default)]
pub(crate) enum Step {
    #[default]
    Idle,
    Asking,
    Running,
    Done(Vec<String>),
}

#[derive(Debug, Default)]
pub(crate) struct EraseState {
    pub(crate) step: Step,
    /// Tests erase this directory, never a real one.
    #[cfg(test)]
    pub(crate) root: Option<PathBuf>,
}

impl EraseState {
    /// The page closed: its question and its result go, a running erase stays.
    pub(crate) fn leave(&mut self) {
        if !matches!(self.step, Step::Running) {
            self.step = Step::Idle;
        }
    }

    /// The saved hosts and the Herdr 2 layouts this run erases.
    pub(crate) fn places(&self) -> crate::Result<(Store, Option<PathBuf>)> {
        #[cfg(test)]
        {
            let root = self
                .root
                .clone()
                .ok_or_else(|| crate::Error::Settings("no test directory".into()))?;
            let layouts = root.join("herdr2");
            Ok((Store { root }, Some(layouts)))
        }
        #[cfg(not(test))]
        {
            Ok((crate::setup::store()?, crate::core::workspace_root()))
        }
    }
}

#[cfg(test)]
#[path = "erase_tests.rs"]
mod tests;
