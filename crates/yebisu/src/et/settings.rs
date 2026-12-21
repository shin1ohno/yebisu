//! Each saved host's ET setting (E2b): the destination its Herdr 2 links
//! dial ET at, and its limit. A host without one dials SSH, which is the
//! default and what every host did before.
//!
//! The settings live in their own file beside the hosts file
//! (`yebisu-et.json` in the same container directory), so the hosts file
//! and its strict decode (`hosts.rs`) are unchanged and a build without ET
//! reads the hosts as before. The file is written through a pending file
//! and a rename, as the hosts file is. A file that does not decode counts
//! as no setting: every host dials SSH.
//!
//! An entry names its limit only when it is not the default: a host saved
//! before the limit existed (`{"destination": ...}`) reads as Tailscale only,
//! and such a host's entry is written back byte for byte as it was. A build
//! before the limit refuses a file with a `"limit"` key whole, so it dials
//! every host over SSH rather than over ET outside the tailnet.
//!
//! An entry has no `"destination"` key only for a host set to no limit that
//! dials ET at its own address (`{"limit": "any"}`); an entry without one
//! under Tailscale only, or with an empty one, refuses the file. A build
//! before the optional destination refuses such a file whole as well.
use super::{
    destination::{Destination, HostEt, Limit},
    registry,
};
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

/// The ET setting of each saved target that has one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EtSettings {
    hosts: BTreeMap<String, HostEt>,
}

impl EtSettings {
    /// `target`'s ET setting; `None` dials SSH.
    pub(crate) fn host(&self, target: &str) -> Option<&HostEt> {
        self.hosts.get(target)
    }

    /// Sets or, with `None`, clears `target`'s setting.
    pub(crate) fn set(&mut self, target: &str, et: Option<HostEt>) {
        match et {
            Some(et) => {
                self.hosts.insert(target.to_owned(), et);
            }
            None => {
                self.hosts.remove(target);
            }
        }
    }

    pub(crate) fn encode(&self) -> String {
        let hosts: serde_json::Map<String, serde_json::Value> = self
            .hosts
            .iter()
            .map(|(target, et)| {
                let mut entry = serde_json::Map::new();
                if let Some(destination) = et.destination() {
                    entry.insert(
                        "destination".to_owned(),
                        destination.as_str().to_owned().into(),
                    );
                }
                if et.limit() != Limit::Tailscale {
                    entry.insert("limit".to_owned(), et.limit().name().to_owned().into());
                }
                (target.clone(), serde_json::Value::Object(entry))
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
                .filter(|entry| {
                    entry
                        .keys()
                        .all(|key| key == "destination" || key == "limit")
                })
                .ok_or_else(|| invalid("invalid ET host entry"))?;
            let destination = match entry.get("destination") {
                None => None,
                Some(destination) => Some(
                    destination
                        .as_str()
                        .and_then(|text| Destination::parse(text).ok())
                        .ok_or_else(|| invalid("invalid ET destination"))?,
                ),
            };
            let limit = match entry.get("limit") {
                None => Limit::default(),
                Some(limit) => limit
                    .as_str()
                    .and_then(Limit::from_name)
                    .ok_or_else(|| invalid("invalid ET destination limit"))?,
            };
            // Only no limit goes without a destination.
            let et =
                HostEt::new(destination, limit).map_err(|_| invalid("missing ET destination"))?;
            settings.hosts.insert(target.clone(), et);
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

/// `target`'s setting in `root`; `None` (SSH) also when the file cannot be
/// read: a broken file never selects ET. Read again on every dial.
pub(crate) fn host_in(root: &Path, target: &str) -> Option<HostEt> {
    match load(root) {
        Ok(settings) => settings.host(target).cloned(),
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

/// Sets `target`'s setting in `root`, its destination (or none) and its
/// limit, and revokes its running ET sessions, whose destination or network
/// this may have changed (E2a, revocation): a destination typed or cleared
/// counts as a change. Blocking file I/O: never on the UI thread.
pub(crate) fn change(root: &Path, target: &str, et: Option<HostEt>) -> Result<()> {
    // A file that does not decode is replaced: it selected nothing anyway.
    let mut settings = load(root).unwrap_or_default();
    if settings.host(target) != et.as_ref() {
        settings.set(target, et);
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
