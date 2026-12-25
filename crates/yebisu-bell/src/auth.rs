//! Pairing devices and signing them in: a short-lived token that works once in
//! a QR code, six digits a person confirms at the hub, a device key that signs
//! a fresh challenge for every session, and bearer tokens kept only as digests.
//!
//! [`Auth`] is plain state behind a mutex that is never held across a wait.
//! Limits and lifetimes count the time while this hub sleeps, too. It never
//! decides who is paired: that is the roster of [`crate::devices::Devices`],
//! looked at on every call.
//!
//! Based on the pinned fork's remote control (see PROVENANCE.tsv).

mod age;
mod limits;
mod pairing;
mod qr;
mod session;

pub(crate) use age::Age;
pub use pairing::{Claim, ClaimState, Claimant, MATCHING_LABEL, Stage};
pub use qr::PairingCode;
pub use session::{Challenge, Session, SignedIn};

use crate::{clock::SharedClock, devices::Voucher, origin::Roster, random};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use limits::RateLimiter;
use pairing::Pairings;
use session::Sessions;
use std::{
    net::IpAddr,
    sync::{Mutex, MutexGuard, PoisonError},
};
use tokio::sync::watch;
use yebisu_bell_core::{
    framed::{Framed, SESSION},
    id::{DeviceId, HostId, RequestId},
    trust::{Level, PublicKey},
};

/// Length of every random secret: tokens and nonces.
const SECRET: usize = 32;

/// Why a device was refused, or a pairing did not go on. What a device learns
/// from it is decided in [`crate::http`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("this pairing code was already used")]
    AlreadyClaimed,
    #[error("those are not the digits on the device; the pairing was denied")]
    CodeMismatch,
    #[error("this pairing code has expired")]
    ExpiredToken,
    #[error("this is not a pairing code of this hub")]
    InvalidToken,
    #[error("the device has not proved that a person is present")]
    NeedsPresence,
    #[error("no address a device could reach")]
    NoAddress,
    #[error("no device waits for an answer")]
    NotClaimed,
    #[error("too many requests; try again shortly")]
    RateLimited { retry_ms: u64 },
    #[error("not a paired device")]
    Unauthorized,
    #[error("no such claim")]
    UnknownClaim,
    // keep-sorted end
}

type Result<T, E = crate::Error> = std::result::Result<T, E>;

/// A token bucket: this many at once, then one more every `refill_ms`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rate {
    pub burst: u32,
    pub refill_ms: u64,
}

/// What one client address may try. Answers and requests of a paired device
/// are not limited here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub claims: Rate,
    pub challenges: Rate,
    /// Answers and receipts that no paired device signed.
    pub unsigned: Rate,
    /// Client addresses remembered at most.
    pub addresses: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            claims: Rate {
                burst: 5,
                refill_ms: 12_000,
            },
            challenges: Rate {
                burst: 20,
                refill_ms: 3_000,
            },
            unsigned: Rate {
                burst: 30,
                refill_ms: 1_000,
            },
            addresses: 1_024,
        }
    }
}

/// What a device signs a challenge for. Each one has its own bytes, so a
/// signature for one purpose is worthless for another.
#[derive(Clone, Copy, Debug)]
pub enum Purpose<'a> {
    /// Everyday key: start a session.
    SignIn,
    /// Presence key: let this session type into terminals for five minutes.
    Elevate,
    /// Presence key: pair this watch.
    Watch {
        name: &'a str,
        everyday: &'a PublicKey,
        seal: &'a PublicKey,
    },
}

impl Purpose<'_> {
    const fn level(self) -> Level {
        match self {
            Self::SignIn => Level::Locked,
            Self::Elevate | Self::Watch { .. } => Level::Presence,
        }
    }

    /// The bytes to sign. They name the hub, so a hub cannot pass on a
    /// challenge of another one and sign in there as the device.
    ///
    /// ```text
    /// sign in   framed("yebisu-bell-session-v1", hub, device, nonce)
    /// elevate   framed("yebisu-bell-session-v1", hub, device, nonce, "elevate")
    /// watch     framed("yebisu-bell-session-v1", hub, device, nonce, "watch", name, everyday, seal)
    /// ```
    pub fn signed_bytes(self, hub: &HostId, device: &DeviceId, nonce: &[u8]) -> Vec<u8> {
        let framed = Framed::new(SESSION)
            .bytes(hub.as_bytes())
            .bytes(device.as_bytes())
            .bytes(nonce);
        match self {
            Self::SignIn => framed,
            Self::Elevate => framed.text("elevate"),
            Self::Watch {
                name,
                everyday,
                seal,
            } => framed
                .text("watch")
                .text(name)
                .bytes(&everyday.point())
                .bytes(&seal.point()),
        }
        .finish()
    }
}

impl Voucher {
    /// Whether `phone`, whose presence key this is, vouched at `hub` for the
    /// watch with this everyday key.
    pub(crate) fn holds(
        &self,
        hub: &HostId,
        phone: &DeviceId,
        presence: &PublicKey,
        everyday: &PublicKey,
    ) -> bool {
        let purpose = Purpose::Watch {
            name: &self.name,
            everyday,
            seal: &self.seal,
        };
        decode::<SECRET>(&self.nonce).is_some_and(|nonce| {
            let signed = purpose.signed_bytes(hub, phone, &nonce);
            presence.verify(&signed, &self.signature).is_ok()
        })
    }
}

#[derive(Debug)]
struct State {
    claims: RateLimiter<IpAddr>,
    challenges: RateLimiter<IpAddr>,
    unsigned: RateLimiter<IpAddr>,
    pairings: Pairings,
    sessions: Sessions,
}

/// Pairing, challenges and sessions of one hub.
pub struct Auth {
    hub: HostId,
    clock: SharedClock,
    age: Mutex<Age>,
    roster: Roster,
    state: Mutex<State>,
    stage: watch::Sender<Stage>,
}

impl Auth {
    pub fn new(hub: HostId, roster: Roster, clock: SharedClock, limits: Limits) -> Self {
        let limiter = |rate: Rate| RateLimiter::new(rate.burst, rate.refill_ms, limits.addresses);
        Self {
            hub,
            age: Mutex::new(Age::new(&*clock)),
            clock,
            roster,
            state: Mutex::new(State {
                claims: limiter(limits.claims),
                challenges: limiter(limits.challenges),
                unsigned: limiter(limits.unsigned),
                pairings: Pairings::default(),
                sessions: Sessions::default(),
            }),
            stage: watch::Sender::new(Stage::Closed),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Milliseconds since the start, for everything that ends after a while.
    fn now(&self) -> u64 {
        let mut age = self.age.lock().unwrap_or_else(PoisonError::into_inner);
        age.now(&*self.clock)
    }

    fn show(&self, state: &State) {
        let Some(stage) = state.pairings.stage() else {
            return;
        };
        self.stage.send_if_modified(|current| {
            let changed = *current != stage;
            *current = stage;
            changed
        });
    }

    /// Opens a pairing and returns its token; an older one stops working.
    pub fn open_pairing(&self) -> Result<String> {
        let token = random::bytes::<SECRET>()?;
        let mut state = self.lock();
        state.pairings.open(&token, self.now())?;
        self.show(&state);
        Ok(encode(&token))
    }

    /// Where the pairing stands, for the person at the hub.
    pub fn stage(&self) -> watch::Receiver<Stage> {
        self.stage.subscribe()
    }

    /// Lets what is overdue expire. Returns whether a pairing is still open.
    pub fn expire_pairing(&self) -> bool {
        let mut state = self.lock();
        state.pairings.expire(self.now());
        self.show(&state);
        state.pairings.is_open()
    }

    /// A device claims the token it scanned.
    pub fn claim(&self, client: IpAddr, token: &str, claimant: Claimant) -> Result<Claim> {
        let now = self.now();
        let mut state = self.lock();
        limited(state.claims.allow(client, now))?;
        let (nonce, claim) = (random::bytes()?, random::bytes()?);
        let claimed = state.pairings.claim(token, claimant, nonce, claim, now);
        self.show(&state);
        let mut claim = claimed?;
        // The device's clock may be off, and only the hub's lifetime counts.
        claim.expires_ms = self.clock.wall_ms().saturating_add(claim.expires_ms);
        Ok(claim)
    }

    /// Where a claim stands, for the device that made it.
    pub fn claim_state(&self, claim: &str) -> Result<ClaimState> {
        let mut state = self.lock();
        state.pairings.expire(self.now());
        self.show(&state);
        Ok(state.pairings.claim_state(claim)?)
    }

    /// The person at the hub confirms the digits the device shows. Other digits
    /// deny the pairing. The caller stores the device and then calls
    /// [`Auth::settle_pairing`]; until then the device is told to wait.
    pub fn accept_pairing(&self, code: &str) -> Result<Claimant> {
        let mut state = self.lock();
        let accepted = state.pairings.accept(code, self.now());
        self.show(&state);
        Ok(accepted?)
    }

    /// Ends an accepted pairing: with the stored device, or denied when it
    /// could not be stored.
    pub fn settle_pairing(&self, device: Option<DeviceId>) {
        let mut state = self.lock();
        state.pairings.settle(device);
        self.show(&state);
    }

    /// Denies a claim that waits, and voids a token nobody claimed.
    pub fn close_pairing(&self) {
        let mut state = self.lock();
        state.pairings.close();
        self.show(&state);
    }

    /// A challenge for `device`. An unknown device gets one that nothing can
    /// answer, so nobody learns here who is paired.
    pub fn challenge(&self, client: IpAddr, device: &DeviceId) -> Result<Challenge> {
        let now = self.now();
        let paired = self.roster.borrow().contains_key(device);
        let (id, nonce) = (random::bytes()?, random::bytes()?);
        let mut state = self.lock();
        limited(state.challenges.allow(client, now))?;
        if paired {
            state.sessions.challenge(device, id, nonce, now);
        }
        Ok(Challenge::new(id, nonce, self.clock.wall_ms()))
    }

    /// Checks one signed challenge and returns who signed it. The challenge is
    /// used up whatever the outcome.
    fn prove(
        &self,
        challenge: &str,
        signature: &str,
        purpose: Purpose<'_>,
    ) -> Result<(DeviceId, [u8; SECRET])> {
        let pending = self
            .lock()
            .sessions
            .take(challenge, self.now())
            .ok_or(Error::Unauthorized)?;
        let keys = self
            .roster
            .borrow()
            .get(&pending.device)
            .cloned()
            .ok_or(Error::Unauthorized)?;
        let key = keys.key(purpose.level()).ok_or(Error::NeedsPresence)?;
        let signed = purpose.signed_bytes(&self.hub, &pending.device, &pending.nonce);
        key.verify(&signed, signature)
            .map_err(|_| Error::Unauthorized)?;
        Ok((pending.device, pending.nonce))
    }

    pub fn sign_in(&self, challenge: &str, signature: &str) -> Result<SignedIn> {
        let (device, _) = self.prove(challenge, signature, Purpose::SignIn)?;
        let token = random::bytes()?;
        self.lock().sessions.start(device, &token, self.now());
        Ok(SignedIn::new(device, &token, self.clock.wall_ms()))
    }

    /// The session of a bearer token, while it lasts and its device is paired.
    pub fn session(&self, bearer: &str) -> Option<Session> {
        let session = self.lock().sessions.find(bearer, self.now())?;
        self.roster
            .borrow()
            .contains_key(&session.device)
            .then_some(session)
    }

    /// Lets `session` type into terminals for a while. Returns until when.
    pub fn elevate(&self, session: &Session, challenge: &str, signature: &str) -> Result<u64> {
        let (signer, _) = self.prove(challenge, signature, Purpose::Elevate)?;
        self.same_device(session, signer)?;
        let left = self
            .lock()
            .sessions
            .elevate(session, self.now())
            .ok_or(Error::Unauthorized)?;
        Ok(self.clock.wall_ms().saturating_add(left))
    }

    /// Whether the person at `session`'s device proved presence just now.
    pub fn is_elevated(&self, session: &Session) -> bool {
        self.lock().sessions.is_elevated(session, self.now())
    }

    /// Checks that the person at `session`'s phone wants this watch paired.
    pub fn vouch(
        &self,
        session: &Session,
        challenge: &str,
        signature: &str,
        watch: &Claimant,
    ) -> Result<Voucher> {
        let purpose = Purpose::Watch {
            name: &watch.name,
            everyday: &watch.keys.everyday,
            seal: &watch.seal,
        };
        let (signer, nonce) = self.prove(challenge, signature, purpose)?;
        self.same_device(session, signer)?;
        Ok(Voucher {
            nonce: encode(&nonce),
            name: watch.name.clone(),
            seal: watch.seal.clone(),
            signature: signature.to_owned(),
        })
    }

    fn same_device(&self, session: &Session, signer: DeviceId) -> Result<()> {
        if signer != session.device {
            return Err(Error::Unauthorized.into());
        }
        Ok(())
    }

    /// Whether this is the first time `session` sends this input. A request
    /// whose reply was lost must not type its keys a second time.
    pub fn first_input(&self, session: &Session, request: RequestId) -> bool {
        self.lock().sessions.first_input(session, request)
    }

    /// Counts an envelope that no paired device signed.
    pub fn unsigned(&self, client: IpAddr) -> Result<()> {
        let now = self.now();
        Ok(limited(self.lock().unsigned.allow(client, now))?)
    }
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Auth").finish_non_exhaustive()
    }
}

fn limited(allowed: Result<(), u64>) -> Result<(), Error> {
    allowed.map_err(|retry_ms| Error::RateLimited { retry_ms })
}

pub(crate) fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decodes base64url without padding into exactly `N` bytes, refusing another
/// length before decoding, so a request cannot make it allocate.
pub(crate) fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    if Some(text.len()) != base64::encoded_len(N, false) {
        return None;
    }
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

#[cfg(test)]
mod tests;
