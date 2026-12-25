//! The environment variables each saved host's new Herdr 2 terminals get
//! (herdr-app #1309). They may hold secrets, so they are kept in the iPad's
//! Keychain, never in a file, a log or a command line; the core receives
//! them with `terminal.run`. What the core does with them is its own.
//! Reading and writing block: never on the UI thread.
use std::collections::BTreeMap;

/// The Keychain service of these entries; the account is the saved host.
#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
const SERVICE: &str = "com.shin1ohno.yebisu.host-variables";
const MOST: usize = 64;
pub(crate) const MOST_BYTES: usize = 16 * 1024;

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Variables(BTreeMap<String, String>);

/// The names only: a value may be a secret.
impl std::fmt::Debug for Variables {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Variables {
    pub(crate) fn pairs(&self) -> BTreeMap<&str, &str> {
        let pairs = self.0.iter();
        pairs.map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    /// `line`, `NAME=value NAME2='a value'`, set over these; `NAME=` takes a
    /// variable away. Nothing changes when a word is refused.
    pub(crate) fn edited(&self, line: &str) -> Result<Self, &'static str> {
        let words = crate::core::words(line).ok_or("A quote is not closed")?;
        let mut next = self.clone();
        for word in words {
            let Some((name, value)) = word.split_once('=') else {
                return Err("Write NAME=value");
            };
            let first = name.chars().next().is_some_and(|c| !c.is_ascii_digit());
            if !first || !name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) {
                return Err("A name has letters, digits and _ only");
            }
            if value.contains('\0') {
                return Err("A value cannot hold that character");
            }
            if value.is_empty() {
                next.0.remove(name);
            } else {
                next.0.insert(name.to_owned(), value.to_owned());
            }
        }
        let bytes: usize = next.0.iter().map(|(k, v)| k.len() + v.len()).sum();
        if next.0.len() > MOST || bytes > MOST_BYTES {
            return Err("Too many variables");
        }
        Ok(next)
    }

    fn encode(&self) -> String {
        serde_json::json!(self.0).to_string()
    }

    fn decode(text: &str) -> crate::Result<Self> {
        let read = serde_json::from_str(text).map(Self);
        read.map_err(|_| unreadable())
    }
}

fn unreadable() -> crate::Error {
    crate::Error::Settings("the host's variables cannot be read".into())
}

/// The variables of saved host `host`.
pub(crate) fn load(host: &str) -> crate::Result<Variables> {
    match vault::read(host)? {
        Some(text) => Variables::decode(&text),
        None => Ok(Variables::default()),
    }
}

/// Keeps `variables` for `host`; none removes the entry.
pub(crate) fn save(host: &str, variables: &Variables) -> crate::Result<()> {
    let text = (!variables.0.is_empty()).then(|| variables.encode());
    vault::write(host, text)
}

/// Takes the variables of a host away once `result` says it is deleted; a
/// delete that failed keeps the host, and them.
pub(crate) fn forget_deleted(result: &crate::Result<crate::setup::Reply>) {
    if let Ok(crate::setup::Reply::Deleted(_, host)) = result
        && let Err(error) = save(host, &Variables::default())
    {
        tracing::warn!(%error, "variables of a deleted host stay in the Keychain");
    }
}

#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
mod vault {
    use secrecy::{ExposeSecret as _, SecretString};
    use sheprd_credentials::{keyring_read, keyring_save};

    fn failed(error: impl std::fmt::Display) -> crate::Error {
        crate::Error::Settings(error.to_string())
    }

    pub(super) fn read(host: &str) -> crate::Result<Option<String>> {
        let found = keyring_read(super::SERVICE, host).map_err(failed)?;
        Ok(found.map(|text| text.expose_secret().to_owned()))
    }

    pub(super) fn write(host: &str, text: Option<String>) -> crate::Result<()> {
        let secret = text.map(SecretString::from);
        keyring_save(super::SERVICE, "yebisu", secret.as_ref(), host).map_err(failed)
    }
}

/// Without a signed app there is no Keychain: tests and the Simulator keep
/// them in memory.
#[cfg(not(all(target_os = "ios", not(target_abi = "sim"))))]
mod vault {
    use std::{
        collections::BTreeMap,
        sync::{Mutex, PoisonError},
    };

    static ENTRIES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

    pub(super) fn read(host: &str) -> crate::Result<Option<String>> {
        let entries = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(entries.get(host).cloned())
    }

    pub(super) fn write(host: &str, text: Option<String>) -> crate::Result<()> {
        let mut entries = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
        match text {
            Some(text) => entries.insert(host.to_owned(), text),
            None => entries.remove(host),
        };
        Ok(())
    }
}

/// An entry that does not decode, for tests.
#[cfg(test)]
pub(crate) fn damage(host: &str) {
    let written = vault::write(host, Some("[".into()));
    written.unwrap_or_else(|e| panic!("{e}"));
}

#[cfg(test)]
#[path = "host_env_tests.rs"]
mod tests;
