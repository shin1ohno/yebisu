use p256::SecretKey;
use p256::ecdsa::signature::{Signer as _, Verifier as _};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};

use crate::{Error, Result};

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes)
}

/// A software stand-in for one Secure Enclave key.
#[derive(Clone)]
pub struct Key(SecretKey);

impl Key {
    pub fn new() -> Result<Self> {
        // A random 256-bit number is outside the group about once in 2^32.
        for _ in 0..8 {
            if let Ok(secret) = SecretKey::from_slice(&random::<32>()?) {
                return Ok(Self(secret));
            }
        }
        Err(Error::Crypto("no usable private key"))
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        SecretKey::from_slice(bytes)
            .map(Self)
            .map_err(|_| Error::Crypto("not a private key"))
    }

    pub fn secret(&self) -> &SecretKey {
        &self.0
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.to_bytes().to_vec()
    }

    /// The 65-byte uncompressed SEC1 point.
    pub fn public(&self) -> Vec<u8> {
        SigningKey::from(&self.0)
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec()
    }

    /// 64 bytes `r || s`.
    pub fn sign(&self, message: &[u8]) -> Vec<u8> {
        let signature: Signature = SigningKey::from(&self.0).sign(message);
        signature.to_vec()
    }

    /// The other valid signature of the same message. Apple's keys return either
    /// of the two, so a verifier that accepts only the lower `s` would refuse
    /// about half of all presses.
    pub fn sign_mirrored(&self, message: &[u8]) -> Result<Vec<u8>> {
        let signature: Signature = SigningKey::from(&self.0).sign(message);
        let (r, s) = signature.split_scalars();
        let negated = -*s;
        Signature::from_scalars(r.to_bytes(), negated.to_bytes())
            .map(|mirrored| mirrored.to_vec())
            .map_err(|_| Error::Crypto("mirrored signature"))
    }
}

/// True when `signature` (64 bytes) is valid for the SEC1 `public` key.
pub fn verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = VerifyingKey::from_sec1_bytes(public) else {
        return false;
    };
    Signature::from_slice(signature).is_ok_and(|parsed| key.verify(message, &parsed).is_ok())
}
