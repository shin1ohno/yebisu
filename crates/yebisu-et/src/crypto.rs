//! The packet crypto of EternalTerminal 7.1.1, as ET:src/base/CryptoHandler.cpp
//! (a8318ca) does it with libsodium:
//! - each direction seals with XSalsa20-Poly1305 (crypto_secretbox_easy, tag
//!   first) under the passkey; the 24-byte nonce starts at zero with its last
//!   byte naming the direction (0 client to server, 1 server to client,
//!   ET:src/base/Headers.hpp:217-218) and is incremented as a little-endian
//!   number before every packet (CryptoHandler.cpp:114-115, :185-193, :216-225);
//! - a receiver advances its nonce only for an authentic packet (:195-214);
//! - the handshake proofs are keyed BLAKE2b-256 (crypto_generichash) over
//!   NUL-separated fields (:11-50, :54-100).
//!
//! No key and nonce pair is used twice: [`Endpoint::new`] consumes the
//! [`Passkey`], each direction has one counter that only grows, and this client
//! never rekeys, because it treats a reset recovery as a loss
//! (docs/et-transport.md, threats T6 and T16).

use blake2::Blake2bMac;
use blake2::digest::Mac as _;
use blake2::digest::consts::U32;
use crypto_secretbox::aead::Aead as _;
use crypto_secretbox::{Nonce, XSalsa20Poly1305};

use crate::proto::{ConnectStatus, PROTOCOL_VERSION, PacketType};
use crate::secret::{ClientId, PASSKEY_LEN, Passkey};
use crate::wire::SealedPacket;
use crate::{Error, Result};

/// Bytes of a secretbox nonce, crypto_secretbox_NONCEBYTES.
pub const NONCE_LEN: usize = 24;
/// Bytes of an auth challenge (ET:src/base/CryptoHandler.hpp:16).
pub const CHALLENGE_LEN: usize = 32;
/// Bytes of a reset salt (ET:src/base/CryptoHandler.hpp:15).
pub const SALT_LEN: usize = 32;
/// Bytes of a proof, crypto_generichash_BYTES.
pub const PROOF_LEN: usize = 32;

const CONNECT_PROOF_LABEL: &[u8] = b"EternalTerminal connect auth v2";
const RESET_DECISION_LABEL: &[u8] = b"EternalTerminal reset decision v3";

/// Which way a packet travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// From the client to etserver: CLIENT_SERVER_NONCE_MSB.
    ClientToServer,
    /// From etserver to the client: SERVER_CLIENT_NONCE_MSB.
    ServerToClient,
}

impl Direction {
    /// The nonce's last byte (ET:src/base/Headers.hpp:217-218).
    pub const fn nonce_msb(self) -> u8 {
        match self {
            Self::ClientToServer => 0,
            Self::ServerToClient => 1,
        }
    }
}

/// Which side an [`Endpoint`] plays. A server endpoint exists for test
/// servers; yebisu runs only the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Client,
    Server,
}

/// The nonce of the `counter`-th packet of `direction`, counting from 1. ET
/// increments a 24-byte little-endian number whose last byte holds the
/// direction; a 64-bit counter in its low eight bytes is the same number for
/// every packet before 2^64.
pub fn packet_nonce(direction: Direction, counter: u64) -> [u8; NONCE_LEN] {
    let mut nonce = [0; NONCE_LEN];
    for (byte, value) in nonce.iter_mut().zip(counter.to_le_bytes()) {
        *byte = value;
    }
    nonce[NONCE_LEN - 1] = direction.nonce_msb();
    nonce
}

/// libsodium's crypto_generichash with a 32-byte key and a 32-byte output:
/// keyed BLAKE2b-256.
pub fn keyed_hash(key: &[u8; PASSKEY_LEN], message: &[u8]) -> Result<[u8; PROOF_LEN]> {
    let digest = keyed_mac(key)?
        .chain_update(message)
        .finalize()
        .into_bytes();
    let mut out = [0; PROOF_LEN];
    for (slot, byte) in out.iter_mut().zip(digest.iter()) {
        *slot = *byte;
    }
    Ok(out)
}

/// The MAC keeps the key in its first block and wipes it only under blake2's
/// `zeroize` feature, which stays off here because turning it on changes
/// Cargo.lock; docs/et-transport.md records the copy under T1.
fn keyed_mac(key: &[u8; PASSKEY_LEN]) -> Result<Blake2bMac<U32>> {
    <Blake2bMac<U32> as blake2::digest::KeyInit>::new_from_slice(key).map_err(|_| Error::Primitive)
}

/// Keys a cipher from the passkey. The cipher keeps its own copy of the key
/// and wipes it when it drops, but moving the cipher may leave earlier copies
/// on the stack, so the wipe is best effort (docs/et-transport.md, T1).
fn cipher(passkey: &Passkey) -> Result<XSalsa20Poly1305> {
    <XSalsa20Poly1305 as crypto_secretbox::KeyInit>::new_from_slice(passkey.key())
        .map_err(|_| Error::Primitive)
}

/// One side of a session's crypto: the only sealer and opener its passkey
/// gets, and the prover that answers the handshake.
pub struct Endpoint {
    pub sealer: Sealer,
    pub opener: Opener,
    pub prover: Prover,
}

impl Endpoint {
    /// Takes the passkey, so one Passkey keys one endpoint. Parsing the same
    /// text again would make a second endpoint whose nonces restart at zero,
    /// so the session layer parses etterminal's passkey once (T6).
    pub fn new(passkey: Passkey, role: Role) -> Result<Self> {
        let (send, receive) = match role {
            Role::Client => (Direction::ClientToServer, Direction::ServerToClient),
            Role::Server => (Direction::ServerToClient, Direction::ClientToServer),
        };
        Ok(Self {
            sealer: Sealer {
                cipher: cipher(&passkey)?,
                direction: send,
                counter: 0,
            },
            opener: Opener {
                cipher: cipher(&passkey)?,
                direction: receive,
                counter: 0,
            },
            prover: Prover { passkey },
        })
    }
}

/// Seals the packets of one direction.
pub struct Sealer {
    cipher: XSalsa20Poly1305,
    direction: Direction,
    counter: u64,
}

impl Sealer {
    /// Seals `plaintext` under the next nonce. The nonce is spent before it is
    /// used, so not even a failed seal can repeat it.
    pub fn seal(&mut self, kind: PacketType, plaintext: &[u8]) -> Result<SealedPacket> {
        let counter = self.counter.checked_add(1).ok_or(Error::CounterExhausted)?;
        self.counter = counter;
        let nonce = Nonce::from(packet_nonce(self.direction, counter));
        let ciphertext = self
            .cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| Error::Primitive)?;
        Ok(SealedPacket::new(kind, ciphertext))
    }

    /// The packets sealed so far: the counter of the last nonce used.
    pub fn sealed(&self) -> u64 {
        self.counter
    }
}

/// Opens the packets of one direction, in order.
pub struct Opener {
    cipher: XSalsa20Poly1305,
    direction: Direction,
    counter: u64,
}

impl Opener {
    /// Opens the next packet. A packet that fails authentication leaves the
    /// counter where it was (ET:src/base/CryptoHandler.cpp:201-212), so a
    /// forged or replayed packet cannot move this side out of step.
    pub fn open(&mut self, packet: &SealedPacket) -> Result<Vec<u8>> {
        self.open_with(packet, |plaintext| Ok(plaintext.to_vec()))
    }

    /// Opens the next packet and hands its plaintext to `accept`. The counter
    /// advances only when the packet authenticates and `accept` takes it, as
    /// ET's reader uncounts a packet that does not decode
    /// (ET:src/base/BackedReader.cpp:39-45): the next recovery then asks the
    /// peer to send it again instead of skipping it.
    pub fn open_with<T>(
        &mut self,
        packet: &SealedPacket,
        accept: impl FnOnce(&[u8]) -> Result<T>,
    ) -> Result<T> {
        let counter = self.counter.checked_add(1).ok_or(Error::CounterExhausted)?;
        let nonce = Nonce::from(packet_nonce(self.direction, counter));
        let plaintext = self
            .cipher
            .decrypt(&nonce, packet.ciphertext())
            .map_err(|_| Error::Authentication)?;
        let accepted = accept(&plaintext)?;
        self.counter = counter;
        Ok(accepted)
    }

    /// The packets opened so far.
    pub fn opened(&self) -> u64 {
        self.counter
    }
}

/// The server's reset decision in a final ConnectResponse
/// (ET:src/base/ServerConnection.cpp:177-188, :217-229).
pub struct ResetDecision<'a> {
    pub status: ConnectStatus,
    pub reset_required: bool,
    /// Empty when the response carries none.
    pub reset_salt: &'a [u8],
}

/// Holds the passkey for the handshake proofs.
pub struct Prover {
    passkey: Passkey,
}

impl Prover {
    /// ConnectAuth.proof for a challenge, with resetIntent false
    /// (ET:src/base/CryptoHandler.cpp:34-50, :144-170).
    pub fn connection_proof(
        &self,
        client_id: &ClientId,
        challenge: &[u8],
    ) -> Result<[u8; PROOF_LEN]> {
        check_challenge(challenge)?;
        let version = PROTOCOL_VERSION.to_string();
        let id = client_id.as_str();
        let id_len = id.len().to_string();
        let challenge_len = challenge.len().to_string();
        let message = joined(
            CONNECT_PROOF_LABEL,
            &[
                version.as_bytes(),
                id_len.as_bytes(),
                id.as_bytes(),
                challenge_len.as_bytes(),
                challenge,
                b"0",
            ],
        );
        keyed_hash(self.passkey.key(), &message)
    }

    /// Checks ConnectResponse.resetProof in constant time
    /// (ET:src/base/CryptoHandler.cpp:11-32, :83-100): the salt must be 32
    /// bytes exactly when a reset is required and empty otherwise.
    pub fn verify_reset_decision(
        &self,
        client_id: &ClientId,
        challenge: &[u8],
        decision: &ResetDecision<'_>,
        proof: &[u8],
    ) -> Result<()> {
        check_challenge(challenge)?;
        let salt = decision.reset_salt;
        let salt_fits = if decision.reset_required {
            salt.len() == SALT_LEN
        } else {
            salt.is_empty()
        };
        if !salt_fits {
            return Err(Error::ResetSalt(salt.len()));
        }
        let version = PROTOCOL_VERSION.to_string();
        let challenge_len = challenge.len().to_string();
        let status = decision.status.wire().to_string();
        let reset: &[u8] = if decision.reset_required { b"1" } else { b"0" };
        let salt_len = salt.len().to_string();
        let message = joined(
            RESET_DECISION_LABEL,
            &[
                version.as_bytes(),
                client_id.as_str().as_bytes(),
                challenge_len.as_bytes(),
                challenge,
                status.as_bytes(),
                reset,
                salt_len.as_bytes(),
                salt,
            ],
        );
        keyed_mac(self.passkey.key())?
            .chain_update(&message)
            .verify_slice(proof)
            .map_err(|_| Error::ResetProof)
    }
}

fn check_challenge(challenge: &[u8]) -> Result<()> {
    if challenge.len() == CHALLENGE_LEN {
        Ok(())
    } else {
        Err(Error::ChallengeLength(challenge.len()))
    }
}

/// `label`, then each part after a NUL, as CryptoHandler.cpp builds its proof
/// messages.
fn joined(label: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut message = label.to_vec();
    for part in parts {
        message.push(0);
        message.extend_from_slice(part);
    }
    message
}
