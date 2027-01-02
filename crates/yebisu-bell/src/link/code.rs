//! The join code: what a new satellite needs to reach the hub, to recognise it,
//! and to be let in once.
//!
//! It is copied from one terminal to another, so it is one word without any
//! character that a shell would take for itself.

use super::{Error, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::fmt;

const PREFIX: &str = "yb1.";
pub(super) const SECRET: usize = 32;
/// More than a hub gives out.
const MAX_ADDRESSES: usize = 8;
const MAX_CODE: usize = 1_024;

/// `yb1.` and the base64url of token, fingerprint and addresses, the addresses
/// as `HOST:PORT` with a space between two.
#[derive(Clone, PartialEq, Eq)]
pub struct JoinCode {
    pub token: [u8; SECRET],
    /// SHA-256 of the hub's certificate authority.
    pub fingerprint: [u8; 32],
    /// `https://ADDRESS:PORT`, best first.
    pub addresses: Vec<String>,
}

impl fmt::Debug for JoinCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JoinCode")
            .field("addresses", &self.addresses)
            .finish_non_exhaustive()
    }
}

impl JoinCode {
    pub fn encode(&self) -> String {
        let mut bytes = Vec::with_capacity(128);
        bytes.extend_from_slice(&self.token);
        bytes.extend_from_slice(&self.fingerprint);
        let short = |url: &String| url.trim_start_matches("https://").to_owned();
        let addresses: Vec<String> = self.addresses.iter().map(short).collect();
        bytes.extend_from_slice(addresses.join(" ").as_bytes());
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn parse(code: &str) -> Result<Self> {
        let text = code.trim().strip_prefix(PREFIX).ok_or(Error::Code)?;
        if text.len() > MAX_CODE {
            return Err(Error::Code);
        }
        let bytes = URL_SAFE_NO_PAD.decode(text).map_err(|_| Error::Code)?;
        let (token, rest) = bytes.split_first_chunk::<SECRET>().ok_or(Error::Code)?;
        let (fingerprint, rest) = rest.split_first_chunk::<32>().ok_or(Error::Code)?;
        let text = std::str::from_utf8(rest).map_err(|_| Error::Code)?;
        let addresses: Vec<String> = text
            .split(' ')
            .map(|address| format!("https://{address}"))
            .collect();
        let usable = addresses.len() <= MAX_ADDRESSES
            && addresses
                .iter()
                .all(|address| super::dial::target(address).is_some());
        if !usable {
            return Err(Error::Code);
        }
        Ok(Self {
            token: *token,
            fingerprint: *fingerprint,
            addresses,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
