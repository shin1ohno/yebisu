//! Session secrets: the passkey that keys every packet and the client id that
//! names the session (docs/et-transport.md, "Trust design").
//!
//! Neither type implements Debug, Display, Clone or serde, so no log line,
//! panic message, crash report or saved file can carry one (threats T1, T9).
//! The passkey's bytes are wiped where they rest when it drops. Copies are
//! not: moving a Passkey may leave its 32 bytes in the old stack slot, and a
//! primitive may copy them while keying, so the wipe is best effort.

use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::{Error, Result};

/// Bytes in a passkey: crypto_secretbox_KEYBYTES, filled by etterminal with
/// letters and digits (ET:src/terminal/TerminalMain.cpp:152,
/// ET:src/base/Headers.hpp:595-607).
pub const PASSKEY_LEN: usize = 32;
/// Characters in a client id (ET:src/terminal/TerminalMain.cpp:153).
pub const CLIENT_ID_LEN: usize = 16;

/// The storage of a passkey's bytes, wiped on drop.
type KeyBytes = Zeroizing<[u8; PASSKEY_LEN]>;

/// The session key etterminal prints after `IDPASSKEY:`. Its ASCII bytes are
/// the key of both packet directions and of the handshake proofs
/// (ET:src/base/CryptoHandler.cpp:102-116, :144-170). Memory only.
pub struct Passkey {
    bytes: KeyBytes,
}

impl Passkey {
    /// Accepts exactly 32 ASCII letters or digits: the alphabet etterminal
    /// draws from, which the C++ client also checks
    /// (ET:src/terminal/SshSetupHandler.cpp:42-46).
    pub fn from_ascii(text: &[u8]) -> Result<Self> {
        if text.len() != PASSKEY_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {
            return Err(Error::Passkey);
        }
        let mut bytes = KeyBytes::from([0; PASSKEY_LEN]);
        for (slot, byte) in bytes.iter_mut().zip(text) {
            *slot = *byte;
        }
        Ok(Self { bytes })
    }

    /// The key bytes, for the crypto layer only.
    pub(crate) fn key(&self) -> &[u8; PASSKEY_LEN] {
        &self.bytes
    }
}

impl ZeroizeOnDrop for Passkey {}

/// The session's name, sent in clear in every ConnectRequest
/// (ET:proto/ET.proto:12-19). etserver treats it as public, but whoever knows
/// it can take the connection over (docs/et-transport.md, T9), so it has no
/// Debug or Display either.
pub struct ClientId {
    text: String,
}

impl ClientId {
    /// Accepts exactly 16 ASCII letters or digits
    /// (ET:src/terminal/SshSetupHandler.cpp:42-46).
    pub fn from_ascii(text: &[u8]) -> Result<Self> {
        if text.len() != CLIENT_ID_LEN || !text.iter().all(u8::is_ascii_alphanumeric) {
            return Err(Error::ClientId);
        }
        let text = String::from_utf8(text.to_vec()).map_err(|_| Error::ClientId)?;
        Ok(Self { text })
    }

    /// The id as ConnectRequest and the proofs carry it.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}
