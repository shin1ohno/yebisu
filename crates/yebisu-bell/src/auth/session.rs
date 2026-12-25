//! Challenges and sessions. A challenge works once and for a minute; a session
//! is a bearer token of which only the SHA-256 is kept, in memory only.

use super::{SECRET, decode, encode};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use yebisu_bell_core::{
    framed::sha256,
    id::{DeviceId, RequestId},
};

/// How long a challenge can be answered.
pub(super) const CHALLENGE_TTL_MS: u64 = 60_000;
/// How long a bearer token is accepted.
pub(super) const SESSION_TTL_MS: u64 = 12 * 60 * 60 * 1_000;
/// How long a session may type into terminals after a proof of presence.
pub(super) const ELEVATION_MS: u64 = 5 * 60 * 1_000;
/// Unanswered challenges kept per device; a new one ends the oldest.
const MAX_CHALLENGES: usize = 8;
/// Sessions kept per device; a new one ends the oldest.
const MAX_SESSIONS: usize = 16;
/// Inputs a session remembers, so a repeated request types nothing.
const MAX_INPUTS: usize = 64;

type ChallengeId = [u8; 16];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Challenge {
    pub challenge: String,
    /// 32 random bytes, base64url.
    pub nonce: String,
    pub expires_ms: u64,
}

impl Challenge {
    pub(super) fn new(id: ChallengeId, nonce: [u8; SECRET], now_wall_ms: u64) -> Self {
        Self {
            challenge: encode(&id),
            nonce: encode(&nonce),
            expires_ms: now_wall_ms.saturating_add(CHALLENGE_TTL_MS),
        }
    }
}

/// A started session. The token is shown once, to the device.
#[derive(Clone)]
pub struct SignedIn {
    pub device: DeviceId,
    pub token: String,
    pub expires_ms: u64,
}

impl SignedIn {
    pub(super) fn new(device: DeviceId, token: &[u8; SECRET], now_wall_ms: u64) -> Self {
        Self {
            device,
            token: encode(token),
            expires_ms: now_wall_ms.saturating_add(SESSION_TTL_MS),
        }
    }
}

impl std::fmt::Debug for SignedIn {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SignedIn")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// A live session, as the request that carried its token found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub device: DeviceId,
    /// SHA-256 of the bearer token.
    key: [u8; 32],
}

#[derive(Debug)]
pub(super) struct Pending {
    pub(super) device: DeviceId,
    pub(super) nonce: [u8; SECRET],
    issued_ms: u64,
}

#[derive(Debug)]
struct Live {
    device: DeviceId,
    issued_ms: u64,
    elevated_ms: Option<u64>,
    inputs: VecDeque<RequestId>,
}

#[derive(Debug, Default)]
pub(super) struct Sessions {
    challenges: HashMap<ChallengeId, Pending>,
    live: HashMap<[u8; 32], Live>,
}

fn young(issued_ms: u64, now_ms: u64, ttl_ms: u64) -> bool {
    now_ms.saturating_sub(issued_ms) < ttl_ms
}

/// Removes the oldest of `device`'s entries when it already has `limit`.
fn make_room<K: Copy + Eq + std::hash::Hash, V>(
    entries: &mut HashMap<K, V>,
    limit: usize,
    age: impl Fn(&V) -> Option<u64>,
) {
    let owned = || {
        entries
            .iter()
            .filter_map(|(key, entry)| Some((age(entry)?, *key)))
    };
    if owned().count() >= limit
        && let Some(oldest) = owned().min_by_key(|(issued, _)| *issued)
    {
        entries.remove(&oldest.1);
    }
}

impl Sessions {
    pub(super) fn challenge(
        &mut self,
        device: &DeviceId,
        id: ChallengeId,
        nonce: [u8; SECRET],
        now_ms: u64,
    ) {
        self.challenges
            .retain(|_, pending| young(pending.issued_ms, now_ms, CHALLENGE_TTL_MS));
        make_room(&mut self.challenges, MAX_CHALLENGES, |pending| {
            (&pending.device == device).then_some(pending.issued_ms)
        });
        self.challenges.insert(
            id,
            Pending {
                device: *device,
                nonce,
                issued_ms: now_ms,
            },
        );
    }

    /// Takes a challenge out: it can be answered once, right or wrong.
    pub(super) fn take(&mut self, challenge: &str, now_ms: u64) -> Option<Pending> {
        self.challenges
            .remove(&decode(challenge)?)
            .filter(|pending| young(pending.issued_ms, now_ms, CHALLENGE_TTL_MS))
    }

    pub(super) fn start(&mut self, device: DeviceId, token: &[u8; SECRET], now_ms: u64) {
        self.live
            .retain(|_, live| young(live.issued_ms, now_ms, SESSION_TTL_MS));
        make_room(&mut self.live, MAX_SESSIONS, |live| {
            (live.device == device).then_some(live.issued_ms)
        });
        self.live.insert(
            sha256(token),
            Live {
                device,
                issued_ms: now_ms,
                elevated_ms: None,
                inputs: VecDeque::new(),
            },
        );
    }

    pub(super) fn find(&self, bearer: &str, now_ms: u64) -> Option<Session> {
        let token: [u8; SECRET] = decode(bearer)?;
        let key = sha256(&token);
        let live = self.live.get(&key)?;
        young(live.issued_ms, now_ms, SESSION_TTL_MS).then_some(Session {
            device: live.device,
            key,
        })
    }

    /// Returns how long the elevation lasts.
    pub(super) fn elevate(&mut self, session: &Session, now_ms: u64) -> Option<u64> {
        let live = self.live.get_mut(&session.key)?;
        live.elevated_ms = Some(now_ms);
        Some(ELEVATION_MS)
    }

    pub(super) fn is_elevated(&self, session: &Session, now_ms: u64) -> bool {
        self.live
            .get(&session.key)
            .and_then(|live| live.elevated_ms)
            .is_some_and(|elevated| young(elevated, now_ms, ELEVATION_MS))
    }

    pub(super) fn first_input(&mut self, session: &Session, request: RequestId) -> bool {
        let Some(live) = self.live.get_mut(&session.key) else {
            return false;
        };
        if live.inputs.contains(&request) {
            return false;
        }
        if live.inputs.len() >= MAX_INPUTS {
            live.inputs.pop_front();
        }
        live.inputs.push_back(request);
        true
    }
}
