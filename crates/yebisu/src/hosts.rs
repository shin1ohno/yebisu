//! Container-local endpoint persistence; host fingerprints are always read from pins.
pub(crate) mod commit;
mod delete;
mod display;
pub(crate) mod jump_lines;
pub(crate) mod mutants;
pub(crate) mod pin_owners;
pub(crate) mod route_messages;
pub(crate) mod routes;
mod settings_file;
pub(crate) mod settings_file_guard;
pub(crate) mod ssh_options;

pub(crate) use delete::next_selection;
pub(crate) use display::HostName;
#[cfg(any(target_os = "ios", test))]
pub(crate) use settings_file::SettingsFile;

use crate::{Error, Result};
use herdr_ssh::{KnownHosts, PinName, Pins, Target};
use ssh_options::SshOptions;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read as _, Write as _},
    path::PathBuf,
};

pub(crate) struct Store {
    pub(crate) root: PathBuf,
}

impl Store {
    #[cfg(all(test, not(target_os = "ios")))]
    pub(crate) fn load(&self) -> Result<String> {
        Ok(self.load_hosts()?.selected)
    }

    pub(crate) fn load_hosts(&self) -> Result<SavedHosts> {
        let path = self.root.join("yebisu-hosts.json");
        match fs::File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(65537).read_to_end(&mut bytes)?;
                SavedHosts::decode(&bytes)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let target = match fs::read_to_string(self.root.join("yebisu-target")) {
                    Ok(target) => {
                        parse(&target)?;
                        target
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                    Err(e) => return Err(e.into()),
                };
                Ok(SavedHosts {
                    targets: if target.is_empty() {
                        vec![]
                    } else {
                        vec![target.clone()]
                    },
                    selected: target,
                    names: BTreeMap::new(),
                    ssh_options: BTreeMap::new(),
                })
            }
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(all(test, not(target_os = "ios")))]
    pub(crate) fn save(&self, target: &str) -> Result<()> {
        self.save_with_name(target, None)
    }

    /// Replaces `yebisu-hosts.json` with `hosts`: written to a pending file,
    /// flushed, renamed over the old one and the directory flushed, so a
    /// crash leaves either the old file or the new one, never a mix. Only
    /// `Store::commit` calls it (`hosts/commit.rs`).
    fn write(&self, hosts: &SavedHosts) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        let path = self.root.join("yebisu-target.pending");
        let result = (|| -> Result<()> {
            let mut file = fs::File::create(&path)?;
            file.write_all(hosts.encode().to_string().as_bytes())?;
            file.sync_all()?;
            fs::rename(&path, self.root.join("yebisu-hosts.json"))?;
            fs::File::open(&self.root)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }

    /// The pins of the saved `target`, under its pin name.
    #[cfg(all(test, not(target_os = "ios")))]
    pub(crate) fn pins(&self, target: &str) -> Result<Pins> {
        self.pins_named(&routes::pin_name(&self.load_hosts()?, target)?)
    }

    fn pins_named(&self, name: &PinName) -> Result<Pins> {
        KnownHosts::new(self.root.join("ssh/known_hosts"))
            .pins(name)
            .map_err(|e| Error::Ssh(e.to_string()))
    }

    /// The fingerprints pinned for the saved `target`, under its pin name.
    pub(crate) fn fingerprints(&self, target: &str) -> Result<String> {
        self.fingerprints_named(&routes::pin_name(&self.load_hosts()?, target)?)
    }

    /// The fingerprints pinned under `name`, one per line.
    pub(crate) fn fingerprints_named(&self, name: &PinName) -> Result<String> {
        match self.pins_named(name)? {
            Pins::None => Err(Error::UntrustedHost),
            Pins::Keys(keys) if keys.is_empty() => Err(Error::UntrustedHost),
            Pins::Keys(keys) => Ok(keys
                .iter()
                .map(|k| format!("{} {}", k.algorithm(), k.fingerprint()))
                .collect::<Vec<_>>()
                .join("\n")),
        }
    }

    /// Whether `fingerprint` is the only key pinned for the saved `target`. For
    /// the checks of a session, which say so and never show a pin.
    #[cfg(any(test, feature = "device-check"))]
    pub(crate) fn pins_only(&self, target: &str, fingerprint: &str) -> Result<bool> {
        let pinned = self.fingerprints(target)?;
        let mut keys = pinned.lines().map(|line| line.split_whitespace().last());
        Ok(!fingerprint.is_empty() && keys.all(|key| key == Some(fingerprint)))
    }
}

pub(crate) fn authentication_gate(scan: &sheprd_client::ssh::HostKeyScan) -> Result<()> {
    match scan {
        sheprd_client::ssh::HostKeyScan::Trusted => Ok(()),
        _ => Err(Error::UntrustedHost),
    }
}

fn parse(target: &str) -> Result<Target> {
    if target.len() > 1024 {
        return Err(Error::UntrustedHost);
    }
    Target::parse(target).map_err(|e| Error::Ssh(e.to_string()))
}

#[cfg(all(test, not(target_os = "ios")))]
mod commit_order_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod commit_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod delete_settings_file_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod delete_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod jump_lines_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod pin_owners_tests;
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) mod pin_support;
#[cfg(all(test, not(target_os = "ios")))]
mod route_messages_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod routes_tests;
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) mod scan_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod settings_file_race_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod single_writer_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod ssh_options_tests;
#[cfg(all(test, not(target_os = "ios")))]
mod storage_tests;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(all(test, not(target_os = "ios")))]
mod tests;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SavedHosts {
    pub targets: Vec<String>,
    pub selected: String,
    pub names: BTreeMap<String, String>,
    /// Targets with non-empty SSH options (C1.4); absent means none.
    pub ssh_options: BTreeMap<String, SshOptions>,
}
fn invalid(message: &str) -> Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message).into()
}
pub(crate) const MAX_HOST_NAME_BYTES: usize = 128;
/// The most saved hosts, as the SDK's route table holds.
pub(crate) const MAX_SAVED_HOSTS: usize = sheprd_client::ssh::MAX_ROUTED_HOSTS;

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_HOST_NAME_BYTES && !name.chars().any(char::is_control)
}

impl SavedHosts {
    /// `target`'s stored options, or none.
    pub(crate) fn options_of(&self, target: &str) -> SshOptions {
        self.ssh_options.get(target).cloned().unwrap_or_default()
    }

    /// The file's JSON: `ssh_options` holds only non-empty options, sorted,
    /// and is omitted when no target has any.
    fn encode(&self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "version": 1, "targets": self.targets, "selected": self.selected,
            "names": self.names,
        });
        let options: serde_json::Map<String, serde_json::Value> = self
            .ssh_options
            .iter()
            .filter(|(_, options)| !options.is_empty())
            .map(|(target, options)| (target.clone(), encode_options(options)))
            .collect();
        if !options.is_empty() {
            value["ssh_options"] = serde_json::Value::Object(options);
        }
        value
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > 65536 {
            return Err(invalid("saved hosts too large"));
        }
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| invalid(&e.to_string()))?;
        if value["version"] != 1 {
            return Err(invalid("unsupported saved hosts version"));
        }
        let targets = value["targets"]
            .as_array()
            .ok_or_else(|| invalid("missing hosts"))?;
        if targets.len() > MAX_SAVED_HOSTS {
            return Err(invalid("too many hosts"));
        }
        let mut result = Self::default();
        for target in targets {
            let target = target.as_str().ok_or_else(|| invalid("invalid host"))?;
            parse(target)?;
            if result.targets.iter().any(|t| t == target) {
                return Err(invalid("duplicate host"));
            }
            result.targets.push(target.to_owned());
        }
        result.selected = value["selected"]
            .as_str()
            .ok_or_else(|| invalid("missing selection"))?
            .to_owned();
        if !result.targets.contains(&result.selected)
            && !(result.targets.is_empty() && result.selected.is_empty())
        {
            return Err(invalid("selection is not saved"));
        }
        if let Some(names) = value["names"].as_object() {
            for target in &result.targets {
                if let Some(name) = names.get(target).and_then(serde_json::Value::as_str)
                    && valid_name(name)
                {
                    result.names.insert(target.clone(), name.to_owned());
                }
            }
        }
        if let Some(options) = value.get("ssh_options") {
            result.ssh_options = decode_options(options, &result.targets)?;
        }
        routes::validate(&result).map_err(|error| invalid(&error.to_string()))?;
        Ok(result)
    }
}

fn encode_options(options: &SshOptions) -> serde_json::Value {
    let mut entry = serde_json::Map::new();
    if !options.jumps.is_empty() {
        entry.insert("jumps".into(), serde_json::json!(options.jumps));
    }
    if let Some(alias) = &options.host_key_alias {
        entry.insert("host_key_alias".into(), alias.as_str().into());
    }
    serde_json::Value::Object(entry)
}

/// The strict decode of `ssh_options` (C1.4): any failure refuses the file.
fn decode_options(
    value: &serde_json::Value,
    targets: &[String],
) -> Result<BTreeMap<String, SshOptions>> {
    let entries = value
        .as_object()
        .ok_or_else(|| invalid("invalid SSH options"))?;
    let mut decoded = BTreeMap::new();
    for (target, entry) in entries {
        if !targets.contains(target) {
            return Err(invalid("SSH options for a host that is not saved"));
        }
        let entry = entry
            .as_object()
            .ok_or_else(|| invalid("invalid SSH options"))?;
        let mut options = SshOptions::default();
        for (key, field) in entry {
            match key.as_str() {
                "jumps" => {
                    let jumps = field
                        .as_array()
                        .filter(|jumps| (1..=herdr_ssh::MAX_JUMPS).contains(&jumps.len()))
                        .ok_or_else(|| invalid("invalid jumps"))?;
                    for jump in jumps {
                        let jump = jump.as_str().ok_or_else(|| invalid("invalid jump"))?;
                        options.jumps.push(jump.to_owned());
                    }
                }
                "host_key_alias" => {
                    let alias = field.as_str().ok_or_else(|| invalid("invalid alias"))?;
                    options.host_key_alias =
                        Some(PinName::alias(alias).map_err(|error| invalid(&error.to_string()))?);
                }
                _ => return Err(invalid("unknown SSH option")),
            }
        }
        if !options.is_empty() {
            decoded.insert(target.clone(), options);
        }
    }
    Ok(decoded)
}
