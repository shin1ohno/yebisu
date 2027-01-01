//! The recorder's folder: who this host is, the keys, and where everything is.
//!
//! `key` wraps the key of every terminal and seals the search index. Whoever has
//! it and the files can read them, so it protects a copy of the disk or a
//! backup without it, not against the owner's own programs.

use super::disk::{self, Disk, Plain};
use crate::{Error, Result};
use base64::{Engine, prelude::BASE64_STANDARD};
use rustix::{
    fs::{FlockOperation, flock},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use yebisu_recall::{
    model::{HostId, TerminalUid},
    sealed::Key,
};
use zeroize::Zeroizing;

/// The version of the layout described in docs/night-replay.md.
const VERSION: u32 = 1;
const MAX_SMALL: u64 = 64 << 10;
/// How long a recorder that is just ending is waited for.
const PATIENCE: usize = 20;
const PAUSE: Duration = Duration::from_millis(250);

#[derive(Serialize, Deserialize)]
struct Host {
    host: HostId,
    version: u32,
}

/// Held by the one process that may write. The system lets go of it when that
/// process ends, however it ends.
#[derive(Debug)]
pub struct Lock(#[allow(dead_code)] File);

pub struct Root {
    path: PathBuf,
    host: HostId,
    key: Key,
    mask_key: Zeroizing<Vec<u8>>,
}

impl Root {
    /// `$XDG_STATE_HOME/yebisu-recorder`.
    pub fn default_path() -> PathBuf {
        state_home().join("yebisu-recorder")
    }

    /// Whether [`Self::create`] has finished here before.
    pub fn exists(path: &Path) -> bool {
        path.join("host.json").exists()
    }

    /// Sets the folder up. What is there already is kept: a new key would make
    /// every recording unreadable.
    pub fn create(path: &Path) -> Result<Self> {
        disk::own_folder(path)?;
        for name in ["key", "mask.key"] {
            let path = path.join(name);
            if !path.exists() {
                let text = Zeroizing::new(BASE64_STANDARD.encode(Key::generate()?.expose()));
                put(&path, text.as_bytes())?;
            }
        }
        let host = path.join("host.json");
        if !host.exists() {
            let mut id = [0; 16];
            id.copy_from_slice(&Key::generate()?.expose()[..16]);
            let content = Host {
                host: HostId(id),
                version: VERSION,
            };
            let text = serde_json::to_vec(&content).map_err(|_| Error::refused("host.json"))?;
            // Last, for it says that the rest is there.
            put(&host, &text)?;
        }
        Self::open(path)
    }

    pub fn open(path: &Path) -> Result<Self> {
        if !Self::exists(path) {
            return Err(Error::refused(
                "the recorder is not set up here; run: yebisu-recorder install",
            ));
        }
        disk::own_folder(path)?;
        for name in ["host.json", "key", "mask.key", "config.toml"] {
            // The folder lets nobody else in, so a file that stays as it is, on a
            // disk that takes nothing, is no reason to stop.
            let _ = disk::own_file(&path.join(name));
        }
        let host: Host = serde_json::from_slice(&small(path, "host.json")?)
            .map_err(|_| Error::refused("host.json is damaged"))?;
        if host.version != VERSION {
            return Err(Error::refused(format!(
                "these recordings have layout {}, and this recorder knows only {VERSION}",
                host.version
            )));
        }
        let text = Zeroizing::new(small(path, "key")?);
        let bytes = Zeroizing::new(
            BASE64_STANDARD
                .decode(text.trim_ascii())
                .unwrap_or_default(),
        );
        let bytes = Zeroizing::new(
            <[u8; 32]>::try_from(bytes.as_slice())
                .map_err(|_| Error::refused("the file `key` holds no key"))?,
        );
        Ok(Self {
            path: path.to_owned(),
            host: host.host,
            key: Key::from_bytes(*bytes),
            mask_key: Zeroizing::new(small(path, "mask.key").unwrap_or_default()),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn host(&self) -> HostId {
        self.host
    }

    /// The key of the masking tags; empty when it is missing, and then
    /// `mask::Rules::load` refuses.
    pub fn mask_key(&self) -> &[u8] {
        &self.mask_key
    }

    /// Seals what belongs to no single terminal.
    pub(crate) fn key(&self) -> &Key {
        &self.key
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub(crate) fn terminals(&self) -> PathBuf {
        self.path.join("terminals")
    }

    pub(crate) fn terminal(&self, uid: TerminalUid) -> PathBuf {
        self.terminals().join(uid.to_string())
    }

    pub(crate) fn texts(&self) -> PathBuf {
        self.path.join("text")
    }

    /// The right to write, or `None` while another process has it.
    pub fn lock(&self) -> Result<Option<Lock>> {
        lock(&self.path)
    }

    /// [`Self::lock`], waiting for another process that is about to end.
    pub fn lock_soon(&self) -> Result<Lock> {
        for _ in 0..PATIENCE {
            if let Some(lock) = self.lock()? {
                return Ok(lock);
            }
            thread::sleep(PAUSE);
        }
        Err(Error::refused("another recorder is running already"))
    }

    /// Whether a recorder runs, by its lock.
    pub fn is_locked(&self) -> bool {
        is_locked(&self.path)
    }
}

fn lock(path: &Path) -> Result<Option<Lock>> {
    // This file is written once and never replaced, so everybody locks the same
    // one.
    let file = File::open(path.join("host.json")).map_err(Error::io("host.json"))?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(Lock(file))),
        Err(Errno::WOULDBLOCK) => Ok(None),
        Err(error) => Err(Error::io("the recorder's lock")(error.into())),
    }
}

/// Whether a recorder runs on the folder at `path`, whatever else is wrong there.
pub fn is_locked(path: &Path) -> bool {
    // Only a try tells. It is over at once, and a starting recorder waits.
    matches!(lock(path), Ok(None))
}

/// `$XDG_STATE_HOME`, or its default.
pub fn state_home() -> PathBuf {
    folder("XDG_STATE_HOME", ".local/state")
}

/// `$XDG_CONFIG_HOME`, or its default.
pub fn config_home() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config")
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn folder(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

pub(crate) fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    let disk: &dyn Disk = &Plain;
    disk::replace(disk, path, bytes).map_err(Error::io("a file of the recorder"))
}

fn small(root: &Path, name: &'static str) -> Result<Vec<u8>> {
    disk::read(&root.join(name), MAX_SMALL)
        .map_err(Error::io(name))?
        .ok_or_else(|| Error::refused(format!("the file `{name}` is missing")))
}

#[cfg(test)]
#[path = "root_tests.rs"]
mod tests;
