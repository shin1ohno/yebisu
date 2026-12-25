//! The key of the store. It is in this iPad's Keychain and nowhere else: not in
//! a backup, not on another device.
use yebisu_recall::sealed::Key;

/// Why the Keychain gave no answer. Neither means that there is no key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The iPad is locked. This passes.
    Locked,
    Failed,
}

pub(crate) trait Vault: Send + Sync {
    /// `None` only when the Keychain says that it holds no such key.
    fn read(&self) -> Result<Option<Key>, Refused>;
    fn save(&self, key: &Key) -> Result<(), Refused>;
}

#[cfg(target_os = "ios")]
pub(crate) use keychain::Keychain;

#[cfg(target_os = "ios")]
mod keychain {
    use super::{Refused, Vault};
    use base64::{Engine as _, prelude::BASE64_STANDARD};
    use secrecy::{ExposeSecret as _, SecretString};
    use sheprd_credentials::{Error, ios_keychain, keyring_read, keyring_save};
    use yebisu_recall::sealed::Key;

    const SERVICE: &str = "com.shin1ohno.yebisu.recordings";
    const ACCOUNT: &str = "store-key-v1";

    pub(crate) struct Keychain;

    fn refused(error: Error) -> Refused {
        match error {
            Error::IosKeychain(ios_keychain::Error::Locked) => Refused::Locked,
            _ => Refused::Failed,
        }
    }

    impl Vault for Keychain {
        fn read(&self) -> Result<Option<Key>, Refused> {
            let Some(text) = keyring_read(SERVICE, ACCOUNT).map_err(refused)? else {
                return Ok(None);
            };
            let mut bytes = [0; 32];
            // A value that is not a key is a failure, never a missing key.
            match BASE64_STANDARD.decode_slice(text.expose_secret(), &mut bytes) {
                Ok(32) => Ok(Some(Key::from_bytes(bytes))),
                _ => Err(Refused::Failed),
            }
        }

        fn save(&self, key: &Key) -> Result<(), Refused> {
            let text = SecretString::from(BASE64_STANDARD.encode(key.expose()));
            keyring_save(SERVICE, "yebisu recordings", Some(&text), ACCOUNT).map_err(refused)
        }
    }
}
