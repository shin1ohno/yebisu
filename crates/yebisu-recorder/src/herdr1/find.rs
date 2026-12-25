//! The Herdr 1 servers of this account: the default one and the named ones.
//! Only sockets that are there are looked at; nothing here starts a server.

use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
};

/// Named sessions looked at in one directory.
const MAX_SESSIONS: usize = 256;

/// A socket of one server.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Found {
    /// The session's name, `default` for the one without a name.
    pub session: String,
    pub socket: PathBuf,
}

impl Found {
    /// The server's name in recordings, apart from herdr-core's sessions.
    pub fn name(&self) -> String {
        format!("herdr1:{}", self.session)
    }
}

/// Sockets below `config`, the account's configuration directory.
pub fn servers(config: &Path) -> Vec<Found> {
    let herdr = config.join("herdr");
    let mut found = Vec::new();
    let mut take = |session: String, directory: &Path| {
        let socket = directory.join("herdr.sock");
        if is_ours(&socket) {
            found.push(Found { session, socket });
        }
    };
    take("default".to_owned(), &herdr);
    let sessions = fs::read_dir(herdr.join("sessions")).into_iter().flatten();
    for entry in sessions.flatten().take(MAX_SESSIONS) {
        if let Ok(name) = entry.file_name().into_string() {
            take(name, &entry.path());
        }
    }
    found.sort();
    found
}

/// A socket that belongs to this account.
fn is_ours(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| {
        meta.file_type().is_socket() && meta.uid() == rustix::process::geteuid().as_raw()
    })
}

/// `$XDG_CONFIG_HOME`, or `~/.config`.
pub fn config_home() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".config")))
}

#[cfg(test)]
#[path = "find_tests.rs"]
mod tests;
