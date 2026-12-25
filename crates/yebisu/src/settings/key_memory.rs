//! Which public key this iPad had last, so a new one is noticed (review
//! 8954263055). The SDK makes a key when the Keychain has none, after a
//! restore onto another iPad for example, and every host then refuses it.
//!
//! The file beside the saved hosts holds the public key's SHA-256
//! fingerprint and the saved hosts that have not signed in with this key
//! yet. It never holds a key. It is only a notice: nothing is trusted or
//! sent because of it. A damaged file says nothing and is written anew, so
//! the next new key is noticed.
use crate::{Error, Result, hosts::Store};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

const FILE: &str = "yebisu-last-key.json";
const PENDING: &str = "yebisu-last-key.pending";
const MAX_FILE_BYTES: u64 = 128 * 1024;
/// Hosts the notice names; the rest are counted.
const NAMED: usize = 3;

/// The key worker and a sign-in may both change the file.
static FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq)]
struct Memory {
    fingerprint: String,
    /// Saved hosts that still have the line of an earlier key.
    waiting: Vec<String>,
}

/// The app's container; none in host tests, which give their own.
pub(super) fn app_root() -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        crate::setup::store().ok().map(|store| store.root)
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

/// The fingerprint of an `authorized_line`, whatever its comment says.
fn fingerprint(line: &str) -> Option<String> {
    use base64::Engine as _;
    use sha2::Digest as _;
    let mut fields = line.split(' ').skip(1);
    let (kind, blob) = (fields.next()?, fields.next()?);
    let hash = sha2::Sha256::digest(format!("{kind} {blob}").as_bytes());
    Some(base64::engine::general_purpose::STANDARD_NO_PAD.encode(hash))
}

fn load(root: &Path) -> Result<Option<Memory>> {
    let path = root.join(FILE);
    let size = match fs::metadata(&path) {
        Ok(found) => found.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let memory = if size > MAX_FILE_BYTES {
        None
    } else {
        parse(&fs::read(&path)?)
    };
    if memory.is_none() {
        tracing::warn!("the last key's record is damaged");
    }
    Ok(memory)
}

fn parse(bytes: &[u8]) -> Option<Memory> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let waiting = value["waiting"].as_array()?.iter();
    Some(Memory {
        fingerprint: value["fingerprint"].as_str()?.to_owned(),
        waiting: waiting
            .map(|host| host.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
    })
}

fn save(root: &Path, memory: &Memory) -> Result<()> {
    let body = json!({"fingerprint": memory.fingerprint, "waiting": memory.waiting});
    crate::persist::write_atomic(root, FILE, PENDING, body.to_string().as_bytes())?;
    Ok(())
}

/// The saved hosts that need `line`, this iPad's key as read now: none for
/// the key the file remembers unless some are still waiting, every saved
/// host for another key. The first key ever seen is only remembered.
pub(super) fn waiting_hosts(root: &Path, line: &str) -> Vec<String> {
    let _held = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let result = (|| {
        let Some(fingerprint) = fingerprint(line) else {
            return Ok(Vec::new());
        };
        let targets = Store {
            root: root.to_owned(),
        }
        .load_hosts()?
        .targets;
        let before = load(root)?;
        let waiting = match &before {
            None => Vec::new(),
            Some(memory) if memory.fingerprint == fingerprint => memory
                .waiting
                .iter()
                .filter(|host| targets.contains(host))
                .cloned()
                .collect(),
            Some(_) => targets,
        };
        let now = Memory {
            fingerprint,
            waiting,
        };
        if before.as_ref() != Some(&now) {
            save(root, &now)?;
        }
        Ok::<_, Error>(now.waiting)
    })();
    result.unwrap_or_else(|error| {
        tracing::warn!(%error, "This iPad's last key was not compared");
        Vec::new()
    })
}

/// The key is erased with every host: its fingerprint and their names go.
pub(super) fn forget(root: &Path) {
    let _held = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    for file in [FILE, PENDING] {
        match fs::remove_file(root.join(file)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, "This iPad's last key was not forgotten");
            }
            _ => {}
        }
    }
}

/// `host` accepted this iPad's key: it needs no new line.
pub(crate) fn signed_in(root: &Path, host: &str) {
    let _held = FILE_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let result = load(root).and_then(|memory| match memory {
        Some(mut memory) if memory.waiting.iter().any(|waiting| waiting == host) => {
            memory.waiting.retain(|waiting| waiting != host);
            save(root, &memory)
        }
        _ => Ok(()),
    });
    if let Err(error) = result {
        tracing::warn!(%error, "A host's sign-in was not noted for this iPad's key");
    }
}

/// As [`signed_in`], after a connection that opened, in the app's container.
/// It reads a file: never on the UI thread.
pub(crate) fn accepted(host: &str) {
    if let Some(root) = app_root() {
        signed_in(&root, host);
    }
}

/// What is shown beside the key while `hosts` still need it.
pub(crate) fn notice(hosts: &[String]) -> Option<String> {
    let named = hosts.iter().take(NAMED).cloned().collect::<Vec<_>>();
    let rest = hosts.len().saturating_sub(NAMED);
    (!named.is_empty()).then(|| {
        let more = if rest == 0 {
            String::new()
        } else {
            format!(" and {rest} more")
        };
        format!(
            "This iPad's key is new. Add this line to ~/.ssh/authorized_keys on {}{more}.",
            named.join(", ")
        )
    })
}

#[cfg(test)]
#[path = "key_memory_tests.rs"]
pub(crate) mod tests;
