//! Trust levels and the device keys that prove them (docs/bell-contract.md,
//! "Trust levels"). `Presence` has a key of its own; for `Unlocked` the app
//! vouches that the system let the press through only on an unlocked device.

use crate::{Error, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use p256::ecdsa::{
    Signature, SigningKey, VerifyingKey, signature::Signer as _, signature::Verifier as _,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How much a device proved about the person holding it, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Someone holds the device; it may be locked.
    Locked,
    /// The system gated the press on an unlocked device or a watch on the wrist.
    Unlocked,
    /// The person passed Face ID, Touch ID or the code for this answer.
    Presence,
}

impl Level {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Unlocked => "unlocked",
            Self::Presence => "presence",
        }
    }
}

/// A device's public key, written as the base64url of its 65-byte point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
    pub fn from_point(point: &[u8]) -> Result<Self> {
        if point.len() != 65 || point[0] != 4 {
            return Err(Error::Key);
        }
        VerifyingKey::from_sec1_bytes(point)
            .map(Self)
            .map_err(|_| Error::Key)
    }

    pub fn parse(text: &str) -> Result<Self> {
        let point = URL_SAFE_NO_PAD.decode(text).map_err(|_| Error::Key)?;
        Self::from_point(&point)
    }

    pub fn point(&self) -> Vec<u8> {
        self.0.to_sec1_point(false).as_bytes().to_vec()
    }

    /// The same point as a key to seal to; a device's `seal` key has this type
    /// too, so it is stored and checked like the others.
    pub fn for_sealing(&self) -> p256::PublicKey {
        self.0.into()
    }

    pub fn encoded(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.point())
    }

    /// Checks a 64-byte `r || s` signature over `message`.
    pub fn verify(&self, message: &[u8], signature: &str) -> Result<()> {
        let bytes = URL_SAFE_NO_PAD
            .decode(signature)
            .map_err(|_| Error::Encoding("signature"))?;
        let signature = Signature::from_slice(&bytes).map_err(|_| Error::Signature)?;
        self.0
            .verify(message, &signature)
            .map_err(|_| Error::Signature)
    }
}

impl Serialize for PublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.encoded())
    }
}

impl<'de> Deserialize<'de> for PublicKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// The signing keys of one device. A watch has no presence key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceKeys {
    /// Usable after the first unlock since the device started.
    pub everyday: PublicKey,
    /// Usable once per passed Face ID, Touch ID or code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<PublicKey>,
}

impl DeviceKeys {
    /// Presence must be a key of its own, or the everyday key could speak for it.
    pub fn check(&self) -> Result<()> {
        (self.presence.as_ref() != Some(&self.everyday))
            .then_some(())
            .ok_or(Error::Shape("device keys"))
    }

    /// The key that must have signed an answer of `level`. A presence key that
    /// repeats the everyday key proves nothing more, so it does not count even
    /// when nobody called [`Self::check`].
    pub fn key(&self, level: Level) -> Option<&PublicKey> {
        match level {
            Level::Locked | Level::Unlocked => Some(&self.everyday),
            Level::Presence => self
                .presence
                .as_ref()
                .filter(|presence| *presence != &self.everyday),
        }
    }
}

/// Signs as a device does. The host program uses it for its own identity; the
/// test page uses it to play the devices.
pub fn sign(key: &SigningKey, message: &[u8]) -> String {
    let signature: Signature = key.sign(message);
    URL_SAFE_NO_PAD.encode(signature.to_bytes())
}
