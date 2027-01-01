//! The one pairing a person holds open at the hub: a token in a QR code that
//! works once and for a minute, a device's claim of it, and the six digits the
//! person confirms. Only the token's digest is kept.

use super::{Error, SECRET, decode, encode};
use crate::devices::{DeviceKind, NewDevice};
use serde::Serialize;
use std::collections::VecDeque;
use yebisu_bell_core::{
    framed::{Framed, sha256},
    id::DeviceId,
    trust::{DeviceKeys, PublicKey},
};

/// How long a token can be claimed.
pub(super) const TOKEN_TTL_MS: u64 = 60_000;
/// How long a claim waits for the person at the hub.
pub(super) const APPROVAL_TTL_MS: u64 = 120_000;
/// Finished claims whose end a device can still ask for.
const REMEMBERED: usize = 8;
/// And for how long. A claim is no session: whoever still has an old one should
/// learn nothing from it.
const REMEMBERED_MS: u64 = 5 * 60_000;
/// Label of the bytes the six digits come from.
pub const MATCHING_LABEL: &str = "yebisu-bell-pair-v1";

/// Who claims a pairing code, or which watch a phone vouches for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claimant {
    pub name: String,
    pub kind: DeviceKind,
    pub keys: DeviceKeys,
    pub seal: PublicKey,
}

impl Claimant {
    pub fn into_device(self, enrolled_by: Option<DeviceId>) -> NewDevice {
        NewDevice {
            name: self.name,
            kind: self.kind,
            keys: self.keys,
            seal: self.seal,
            enrolled_by,
            voucher: None,
        }
    }
}

/// What a device learns when its claim is taken.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Claim {
    /// Names the claim when asking for its end; nobody else can know it.
    pub claim: String,
    /// The six digits the device shows.
    pub code: String,
    /// What the digits were made from besides the token and the keys, so the
    /// device can compute them itself.
    pub nonce: String,
    /// When the person's answer comes too late.
    pub expires_ms: u64,
}

/// Where a claim stands, for the device that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimState {
    Waiting,
    Approved(DeviceId),
    Denied,
    Expired,
}

/// Where the pairing stands, for the person at the hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// No pairing was started, or it was closed.
    Closed,
    /// The code is shown; no device has claimed it yet.
    Open,
    /// This device waits. Its screen must show the same digits.
    Claimed {
        name: String,
        kind: DeviceKind,
        code: String,
    },
    Approved(DeviceId),
    Denied,
    Expired,
}

type ClaimId = [u8; 16];

#[derive(Debug, Default)]
pub(super) struct Pairings {
    phase: Phase,
    token: Option<[u8; 32]>,
    /// How claims ended and when, oldest first.
    ended: VecDeque<(ClaimId, ClaimState, u64)>,
    /// The time as it was told last.
    now_ms: u64,
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Closed,
    Open {
        until_ms: u64,
    },
    Claimed {
        claim: ClaimId,
        claimant: Box<Claimant>,
        code: String,
        until_ms: u64,
    },
    /// The person said yes; the device is being stored.
    Accepted {
        claim: ClaimId,
    },
    /// `None` when the token expired before a device claimed it.
    Ended(Option<ClaimState>),
}

impl Pairings {
    /// Refused only while an accepted device is being stored, which takes no
    /// longer than writing a small file.
    pub(super) fn open(&mut self, token: &[u8; SECRET], now_ms: u64) -> Result<(), crate::Error> {
        if matches!(self.phase, Phase::Accepted { .. }) {
            return Err(crate::Error::Busy);
        }
        self.close();
        self.token = Some(sha256(token));
        self.phase = Phase::Open {
            until_ms: now_ms.saturating_add(TOKEN_TTL_MS),
        };
        Ok(())
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(
            self.phase,
            Phase::Open { .. } | Phase::Claimed { .. } | Phase::Accepted { .. }
        )
    }

    /// `None` while an accepted device is being stored: the end follows.
    pub(super) fn stage(&self) -> Option<Stage> {
        Some(match &self.phase {
            Phase::Accepted { .. } => return None,
            Phase::Closed => Stage::Closed,
            Phase::Open { .. } => Stage::Open,
            Phase::Claimed { claimant, code, .. } => Stage::Claimed {
                name: claimant.name.clone(),
                kind: claimant.kind,
                code: code.clone(),
            },
            Phase::Ended(Some(ClaimState::Approved(device))) => Stage::Approved(*device),
            Phase::Ended(Some(ClaimState::Denied)) => Stage::Denied,
            Phase::Ended(None | Some(ClaimState::Expired | ClaimState::Waiting)) => Stage::Expired,
        })
    }

    /// A device claims the token. A second claim means that somebody else has
    /// the code too, so nobody gets in with it.
    pub(super) fn claim(
        &mut self,
        token: &str,
        claimant: Claimant,
        nonce: [u8; SECRET],
        claim: ClaimId,
        now_ms: u64,
    ) -> Result<Claim, Error> {
        let token: [u8; SECRET] = decode(token).ok_or(Error::InvalidToken)?;
        // Comparing digests: how far they agree says nothing about the token.
        if self.token != Some(sha256(&token)) {
            return Err(Error::InvalidToken);
        }
        self.expire(now_ms);
        match &self.phase {
            Phase::Open { .. } => {}
            Phase::Closed | Phase::Ended(None) => return Err(Error::ExpiredToken),
            Phase::Accepted { .. } | Phase::Ended(Some(_)) => return Err(Error::AlreadyClaimed),
            Phase::Claimed { .. } => {
                self.end(ClaimState::Denied);
                return Err(Error::AlreadyClaimed);
            }
        }
        let code = matching_code(&token, &claimant, &nonce);
        self.phase = Phase::Claimed {
            claim,
            claimant: Box::new(claimant),
            code: code.clone(),
            until_ms: now_ms.saturating_add(APPROVAL_TTL_MS),
        };
        Ok(Claim {
            claim: encode(&claim),
            code,
            nonce: encode(&nonce),
            expires_ms: APPROVAL_TTL_MS,
        })
    }

    pub(super) fn claim_state(&self, claim: &str) -> Result<ClaimState, Error> {
        let claim: ClaimId = decode(claim).ok_or(Error::UnknownClaim)?;
        match &self.phase {
            Phase::Claimed { claim: open, .. } | Phase::Accepted { claim: open }
                if *open == claim =>
            {
                Ok(ClaimState::Waiting)
            }
            _ => self
                .ended
                .iter()
                .rev()
                .find(|(ended, ..)| *ended == claim)
                .map(|(_, state, _)| *state)
                .ok_or(Error::UnknownClaim),
        }
    }

    pub(super) fn accept(&mut self, shown: &str, now_ms: u64) -> Result<Claimant, Error> {
        self.expire(now_ms);
        let Phase::Claimed {
            claim,
            claimant,
            code,
            ..
        } = &self.phase
        else {
            return Err(Error::NotClaimed);
        };
        if code != shown {
            self.end(ClaimState::Denied);
            return Err(Error::CodeMismatch);
        }
        let (claim, claimant) = (*claim, (**claimant).clone());
        self.phase = Phase::Accepted { claim };
        Ok(claimant)
    }

    pub(super) fn settle(&mut self, device: Option<DeviceId>) {
        if matches!(self.phase, Phase::Accepted { .. }) {
            self.end(device.map_or(ClaimState::Denied, ClaimState::Approved));
        }
    }

    /// A device that is being stored stays: the person has already said yes.
    pub(super) fn close(&mut self) {
        match self.phase {
            Phase::Claimed { .. } => self.end(ClaimState::Denied),
            Phase::Open { .. } => self.phase = Phase::Closed,
            Phase::Closed | Phase::Accepted { .. } | Phase::Ended(_) => {}
        }
    }

    pub(super) fn expire(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        self.ended
            .retain(|(.., ended_ms)| now_ms.saturating_sub(*ended_ms) < REMEMBERED_MS);
        match self.phase {
            Phase::Open { until_ms } if now_ms >= until_ms => self.phase = Phase::Ended(None),
            Phase::Claimed { until_ms, .. } if now_ms >= until_ms => {
                self.end(ClaimState::Expired);
            }
            _ => {}
        }
    }

    fn end(&mut self, state: ClaimState) {
        if let Phase::Claimed { claim, .. } | Phase::Accepted { claim } = &self.phase {
            if self.ended.len() >= REMEMBERED {
                self.ended.pop_front();
            }
            self.ended.push_back((*claim, state, self.now_ms));
            self.phase = Phase::Ended(Some(state));
        }
    }
}

/// The six digits: the first four bytes of the hash, big-endian, modulo one
/// million. They cover every key of the claim, so a claim with one key swapped
/// shows other digits.
fn matching_code(token: &[u8], claimant: &Claimant, nonce: &[u8]) -> String {
    let presence = claimant
        .keys
        .presence
        .as_ref()
        .map(PublicKey::point)
        .unwrap_or_default();
    let hash = Framed::new(MATCHING_LABEL)
        .bytes(token)
        .bytes(&claimant.keys.everyday.point())
        .bytes(&presence)
        .bytes(&claimant.seal.point())
        .bytes(nonce)
        .sha256();
    let value = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]);
    format!("{:06}", value % 1_000_000)
}
