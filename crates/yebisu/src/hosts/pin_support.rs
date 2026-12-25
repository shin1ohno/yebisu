//! Fixtures for the pin-ownership, route and storage tests: a store root,
//! synthetic host keys, an approved key as the Trust path pins it, and the
//! invariant P oracle (C1.3) read from the real `ssh/known_hosts` file.
use super::{
    SavedHosts, Store,
    accounts::Accounts,
    commit::{Baseline, OfferedKey},
    routes,
    ssh_options::SshOptions,
};
use crate::{Error, Result};
use herdr_ssh::{HostKey, KnownHosts, PinName, Pins};
use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Synthetic ed25519 host keys: the wire encoding of `ssh-ed25519` and 32
/// bytes of 0x11, 0x12, … in base64.
pub(crate) const K1: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIBERERERERERERERERERERERERERERERERERERERERER";
pub(crate) const K2: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIBISEhISEhISEhISEhISEhISEhISEhISEhISEhISEhIS";
pub(crate) const K3: &str = "AAAAC3NzaC1lZDI1NTE5AAAAIBMTExMTExMTExMTExMTExMTExMTExMTExMTExMTExMT";

/// A store root under `target/` with an `ssh` directory.
pub(crate) struct Root(pub(crate) PathBuf);

impl Root {
    pub(crate) fn new(label: &str) -> Result<Self> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/m1-tests")
            .join(format!(
                "{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        fs::create_dir_all(root.join("ssh"))?;
        fs::create_dir_all(root.join("herdr2"))?;
        Ok(Self(root))
    }

    pub(crate) fn store(&self) -> Store {
        Store {
            root: self.0.clone(),
        }
    }

    pub(crate) fn known_hosts_path(&self) -> PathBuf {
        self.0.join("ssh/known_hosts")
    }

    fn known_hosts(&self) -> KnownHosts {
        KnownHosts::new(self.known_hosts_path())
    }

    pub(crate) fn layouts(&self) -> PathBuf {
        self.0.join("herdr2")
    }

    /// Appends a pin of `key` (base64) under `name`, as a stranded or
    /// earlier pin would be.
    pub(crate) fn pin(&self, name: &str, key: &str) -> Result<()> {
        let path = self.known_hosts_path();
        let mut text = fs::read_to_string(&path).unwrap_or_default();
        text.push_str(&format!("{name} ssh-ed25519 {key}\n"));
        fs::write(path, text)?;
        Ok(())
    }

    /// The base64 keys pinned under `name`, in file order.
    pub(crate) fn pinned(&self, name: &str) -> Result<Vec<String>> {
        let text = fs::read_to_string(self.known_hosts_path()).unwrap_or_default();
        Ok(text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(' ');
                (fields.next() == Some(name)).then(|| fields.nth(1).unwrap_or_default().to_owned())
            })
            .collect())
    }

    /// The names that hold pins in `ssh/known_hosts`.
    pub(crate) fn pinned_names(&self) -> BTreeSet<String> {
        fs::read_to_string(self.known_hosts_path())
            .unwrap_or_default()
            .lines()
            .filter_map(|line| line.split(' ').next())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// Invariant P: every pinned name is the pin name of a saved host.
    pub(crate) fn oracle(&self) -> std::result::Result<(), String> {
        let saved = self.store().load_hosts().map_err(|e| e.to_string())?;
        let owned: BTreeSet<String> = saved
            .targets
            .iter()
            .filter_map(|target| routes::pin_name(&saved, target).ok())
            .map(|name| name.as_str().to_owned())
            .collect();
        let unowned: Vec<String> = self
            .pinned_names()
            .into_iter()
            .filter(|name| !owned.contains(name))
            .collect();
        if unowned.is_empty() {
            Ok(())
        } else {
            Err(format!("pins without a saved owner: {unowned:?}"))
        }
    }

    /// The keys pinned under `name`, as `KnownHosts` reads them.
    pub(crate) fn pins(&self, name: &PinName) -> Result<Pins> {
        self.known_hosts()
            .pins(name)
            .map_err(|error| Error::Ssh(error.to_string()))
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The `HostKey` of base64 `key`, read the way `KnownHosts` reads a line.
pub(crate) fn host_key(key: &str) -> Result<HostKey> {
    let scratch = Root::new("key")?;
    fs::write(
        scratch.known_hosts_path(),
        format!("scratch ssh-ed25519 {key}\n"),
    )?;
    match scratch.pins(&PinName::alias("scratch").map_err(|e| Error::Ssh(e.to_string()))?)? {
        Pins::Keys(mut keys) if keys.len() == 1 => keys.pop().ok_or(Error::UntrustedHost),
        _ => Err(Error::UntrustedHost),
    }
}

/// A key the user approved after a scan that read pins under `name`.
pub(crate) struct Approved {
    name: PinName,
    keys: Vec<HostKey>,
    known_hosts: PathBuf,
}

impl Approved {
    pub(crate) fn new(root: &Root, name: &str, key: &str) -> Result<Self> {
        Ok(Self {
            name: pin_name(name)?,
            keys: vec![host_key(key)?],
            known_hosts: root.known_hosts_path(),
        })
    }
}

impl OfferedKey for Approved {
    fn pin_name(&self) -> &PinName {
        &self.name
    }

    fn fingerprints(&self) -> Vec<String> {
        self.keys.iter().map(HostKey::fingerprint).collect()
    }

    fn trust_host_key(&self) -> Result<()> {
        KnownHosts::new(&self.known_hosts)
            .trust(&self.name, &self.keys)
            .map_err(|error| Error::Ssh(error.to_string()))
    }
}

/// A pin name: an alias-shaped name, or a target's own `[host]:port`.
pub(crate) fn pin_name(name: &str) -> Result<PinName> {
    match PinName::alias(name) {
        Ok(name) => Ok(name),
        Err(_) => {
            let host = name.trim_start_matches('[');
            let (host, port) = host.split_once("]:").ok_or(Error::UntrustedHost)?;
            Ok(super::parse(&format!("x@{host}:{port}"))?.pin_name())
        }
    }
}

/// Options with `jumps` and `alias`.
pub(crate) fn options(jumps: &[&str], alias: Option<&str>) -> Result<SshOptions> {
    Ok(SshOptions {
        jumps: jumps.iter().map(|jump| (*jump).to_owned()).collect(),
        host_key_alias: alias.map(pin_name).transpose()?,
    })
}

/// Saved hosts: `targets` in order (the last selected) and `options` per
/// target.
pub(crate) fn hosts(targets: &[&str], options: &[(&str, SshOptions)]) -> SavedHosts {
    SavedHosts {
        targets: targets.iter().map(|target| (*target).to_owned()).collect(),
        selected: targets
            .last()
            .map(|last| (*last).to_owned())
            .unwrap_or_default(),
        names: Default::default(),
        ssh_options: options
            .iter()
            .map(|(target, options)| ((*target).to_owned(), options.clone()))
            .collect(),
    }
}

/// Saves `targets` direct, each pinned under its own name with its key.
pub(crate) fn save_pinned(root: &Root, targets: &[(&str, &str)]) -> Result<()> {
    for (target, key) in targets {
        let name = super::parse(target)?.pin_name();
        root.store().save_and_trust(
            target,
            None,
            &SshOptions::default(),
            &Approved::new(root, name.as_str(), key)?,
            &Baseline::Absent,
        )?;
    }
    Ok(())
}

/// The accounts of `targets`, each saved and trusted with its key. Users of
/// one address share its pins, so only the first of them trusts.
pub(crate) fn accounts(targets: &[(&str, &str)]) -> Result<Accounts> {
    let root = Root::new("accounts")?;
    let store = root.store();
    for target in targets {
        if root.pinned(super::parse(target.0)?.pin_name().as_str())? == [target.1] {
            store.save_host(target.0, None, None, None)?;
        } else {
            save_pinned(&root, &[*target])?;
        }
    }
    known(&root, &Accounts::default())
}

/// The accounts of the hosts saved in `root`, read after `before`.
pub(crate) fn known(root: &Root, before: &Accounts) -> Result<Accounts> {
    Ok(Accounts::read(&root.store())?.after(before))
}

/// `Ok` when `condition` holds, else the failed check's text.
pub(crate) fn check(condition: bool, failed: &str) -> std::result::Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(failed.to_owned())
    }
}
