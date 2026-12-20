//! Each saved host's ET setting (E2b): the destination its Herdr 2 links
//! dial ET at. A host without one dials SSH, which is the default and
//! what every host did before.
//!
//! The settings live in their own file beside the hosts file
//! (`yebisu-et.json` in the same container directory), so the hosts file
//! and its strict decode (`hosts.rs`) are unchanged and a build without ET
//! reads the hosts as before. The file is written through a pending file
//! and a rename, as the hosts file is. A file that does not decode counts
//! as no setting: every host dials SSH.
use super::{destination::Destination, registry};
use crate::{Error, Result};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read as _, Write as _},
    path::Path,
};

/// The file's name in the container directory.
pub(crate) const FILE: &str = "yebisu-et.json";
const PENDING: &str = "yebisu-et.pending";
const MAX_FILE_BYTES: usize = 32 * 1024;
/// The longest saved target the file accepts, as `hosts::parse` does.
const MAX_TARGET_BYTES: usize = 1024;

/// The ET destination of each saved target that has one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EtSettings {
    destinations: BTreeMap<String, Destination>,
}

impl EtSettings {
    /// `target`'s ET destination; `None` dials SSH.
    pub(crate) fn destination(&self, target: &str) -> Option<&Destination> {
        self.destinations.get(target)
    }

    /// Sets or, with `None`, clears `target`'s destination.
    pub(crate) fn set(&mut self, target: &str, destination: Option<Destination>) {
        match destination {
            Some(destination) => {
                self.destinations.insert(target.to_owned(), destination);
            }
            None => {
                self.destinations.remove(target);
            }
        }
    }

    pub(crate) fn encode(&self) -> String {
        let hosts: serde_json::Map<String, serde_json::Value> = self
            .destinations
            .iter()
            .map(|(target, destination)| {
                (
                    target.clone(),
                    serde_json::json!({ "destination": destination.as_str() }),
                )
            })
            .collect();
        serde_json::json!({ "version": 1, "hosts": hosts }).to_string()
    }

    /// The strict decode: any unknown key or invalid value refuses the file.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(invalid("ET settings too large"));
        }
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| invalid("ET settings are not JSON"))?;
        let object = value
            .as_object()
            .ok_or_else(|| invalid("ET settings are not an object"))?;
        if object.keys().any(|key| key != "version" && key != "hosts") {
            return Err(invalid("unknown ET settings key"));
        }
        if value["version"] != 1 {
            return Err(invalid("unsupported ET settings version"));
        }
        let hosts = value["hosts"]
            .as_object()
            .ok_or_else(|| invalid("missing ET hosts"))?;
        if hosts.len() > crate::hosts::MAX_SAVED_HOSTS {
            return Err(invalid("too many ET hosts"));
        }
        let mut settings = Self::default();
        for (target, entry) in hosts {
            if target.is_empty() || target.len() > MAX_TARGET_BYTES {
                return Err(invalid("invalid ET host"));
            }
            let entry = entry
                .as_object()
                .filter(|entry| entry.len() == 1)
                .ok_or_else(|| invalid("invalid ET host entry"))?;
            let destination = entry
                .get("destination")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| invalid("invalid ET destination"))?;
            let destination =
                Destination::parse(destination).map_err(|_| invalid("invalid ET destination"))?;
            settings.destinations.insert(target.clone(), destination);
        }
        Ok(settings)
    }
}

fn invalid(reason: &str) -> Error {
    Error::Settings(reason.to_owned())
}

/// The settings in `root`; none when the file does not exist.
pub(crate) fn load(root: &Path) -> Result<EtSettings> {
    match fs::File::open(root.join(FILE)) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(MAX_FILE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            EtSettings::decode(&bytes)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(EtSettings::default()),
        Err(error) => Err(error.into()),
    }
}

/// `target`'s destination in `root`; `None` (SSH) also when the file cannot
/// be read: a broken file never selects ET.
pub(crate) fn destination_in(root: &Path, target: &str) -> Option<Destination> {
    match load(root) {
        Ok(settings) => settings.destination(target).cloned(),
        Err(error) => {
            tracing::warn!(%error, "ET settings unreadable; dialing SSH");
            None
        }
    }
}

/// Replaces the file in `root` with `settings`: a pending file, flushed,
/// renamed over the old one, and the directory flushed.
fn write(root: &Path, settings: &EtSettings) -> Result<()> {
    fs::create_dir_all(root)?;
    let pending = root.join(PENDING);
    let result = (|| -> Result<()> {
        let mut file = fs::File::create(&pending)?;
        file.write_all(settings.encode().as_bytes())?;
        file.sync_all()?;
        fs::rename(&pending, root.join(FILE))?;
        fs::File::open(root)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(pending);
    }
    result
}

/// Sets `target`'s destination in `root` and revokes its running ET
/// sessions, whose destination this may have changed (E2a, revocation).
/// Blocking file I/O: never on the UI thread.
pub(crate) fn change(root: &Path, target: &str, destination: Option<Destination>) -> Result<()> {
    // A file that does not decode is replaced: it selected nothing anyway.
    let mut settings = load(root).unwrap_or_default();
    if settings.destination(target) != destination.as_ref() {
        settings.set(target, destination);
        write(root, &settings)?;
    }
    registry::revoke_host(target);
    Ok(())
}

/// Forgets a deleted host's setting and ends its ET sessions; a failure is
/// logged, since the host itself is already gone.
pub(crate) fn forget(root: &Path, target: &str) {
    if let Err(error) = change(root, target, None) {
        tracing::warn!(%error, "ET setting of a deleted host not removed");
    }
}
