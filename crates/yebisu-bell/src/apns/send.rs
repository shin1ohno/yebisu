//! One attempt to hand one push to Apple.
//!
//! Adapted from the pinned fork's `crates/sheprd-apns/src/send.rs` (see
//! PROVENANCE.tsv). Changed: one connection for each of Apple's two
//! environments, a connection that let a push time out is never used again,
//! and an attempt always ends in a [`Reply`], so every one can be recorded.

use super::{
    Cause, Config, DeviceToken, Endpoint, Host, Priority, Push, PushType, Reply, Timing, Verdict,
    connect::{Dialer, Requests},
};
use crate::Result;
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::{Request, Response, body::Bytes, body::Incoming};
use sheprd_apns::ProviderToken;
use std::{
    fmt,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use yebisu_bell_core::id::PushId;

/// The most of an error response read; Apple sends a short JSON reason.
const MAX_RESPONSE: usize = 4_096;
/// Apple refuses provider tokens that change more often than this.
const RENEW_S: u64 = 20 * 60;

/// Sends pushes with one key. Shared by all devices, so they share its two
/// connections; HTTP/2 carries their requests side by side.
pub struct Sender {
    config: Config,
    dialer: Dialer,
    timing: Timing,
    token: ProviderToken,
    /// When a provider token was last replaced because Apple called it old.
    renewed_s: Mutex<Option<u64>>,
    production: Lane,
    sandbox: Lane,
}

impl fmt::Debug for Sender {
    /// Without the provider token, which opens Apple's door for an hour.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Sender")
            .field("key_id", &self.config.key_id)
            .field("topic", &self.config.topic)
            .finish_non_exhaustive()
    }
}

/// The kept connection to one environment.
#[derive(Default)]
struct Lane {
    kept: Mutex<Kept>,
    /// Held while connecting, so a burst of pushes opens one connection.
    dialing: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct Kept {
    /// Counts connections, so a late failure of an old one spares its successor.
    number: u64,
    requests: Option<Requests>,
}

impl Lane {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current(&self) -> Option<(u64, Requests)> {
        let kept = self.kept();
        let requests = kept.requests.as_ref()?;
        (!requests.is_closed()).then(|| (kept.number, requests.clone()))
    }

    async fn open(&self, dialer: &Dialer, host: Host) -> Result<(u64, Requests), &'static str> {
        if let Some(open) = self.current() {
            return Ok(open);
        }
        let _dialing = self.dialing.lock().await;
        if let Some(open) = self.current() {
            return Ok(open);
        }
        let requests = dialer.dial(host).await?;
        let mut kept = self.kept();
        kept.number += 1;
        kept.requests = Some(requests.clone());
        Ok((kept.number, requests))
    }

    /// Stops using a connection. Requests already on it run to their own end.
    fn drop_connection(&self, number: u64) {
        let mut kept = self.kept();
        if kept.number == number {
            kept.requests = None;
        }
    }
}

impl Sender {
    pub fn new(config: Config, endpoint: Endpoint, timing: Timing) -> Result<Self> {
        let token = ProviderToken::new(
            config.key.clone(),
            config.team_id.clone(),
            config.key_id.clone(),
        );
        Ok(Self {
            config,
            dialer: Dialer::new(endpoint, timing)?,
            timing,
            token,
            renewed_s: Mutex::new(None),
            production: Lane::default(),
            sandbox: Lane::default(),
        })
    }

    /// The environment the owner configured the key for.
    pub fn environment(&self) -> Host {
        self.config.host
    }

    /// The app that gets the pushes.
    pub fn topic(&self) -> &str {
        &self.config.topic
    }

    fn lane(&self, environment: Host) -> &Lane {
        match environment {
            Host::Production => &self.production,
            Host::Sandbox => &self.sandbox,
        }
    }

    /// Sends `push` to `token` once, within `limit` or the attempt limit,
    /// whichever is shorter. `environment` is the device's, which is where its
    /// token is valid. `now_s` is wall time in seconds.
    pub async fn attempt(
        &self,
        environment: Host,
        token: &DeviceToken,
        push: &Push,
        now_s: u64,
        limit: Duration,
    ) -> Reply {
        if !push.fits() {
            return Reply::refused("size");
        }
        let Ok(bearer) = self.token.current(now_s) else {
            return Reply::refused("key");
        };
        let Ok(request) = push.request(&self.config, environment, token, &bearer) else {
            return Reply::refused("request");
        };
        let lane = self.lane(environment);
        let mut used = None;
        let exchange = async {
            let (number, requests) = lane
                .open(&self.dialer, environment)
                .await
                .map_err(|word| Reply::unreachable(Cause::Connect, word))?;
            used = Some(number);
            exchange(requests, request)
                .await
                .map_err(|cause| Reply::unreachable(cause, "closed"))
        };
        let answer = tokio::time::timeout(limit.min(self.timing.attempt), exchange).await;
        let reply = match (answer, used) {
            (Ok(Ok(reply)), _) => reply,
            (Ok(Err(lost)), Some(number)) => {
                lane.drop_connection(number);
                lost
            }
            (Ok(Err(lost)), None) => lost,
            (Err(_), Some(number)) => {
                lane.drop_connection(number);
                Reply::unreachable(Cause::Silent, "timeout")
            }
            (Err(_), None) => Reply::unreachable(Cause::Connect, "timeout"),
        };
        if reply.verdict == Verdict::StaleKey && !self.renew(&bearer, now_s) {
            return Reply {
                verdict: Verdict::WrongClock,
                ..reply
            };
        }
        reply
    }

    /// Asks Apple whether the key and team are accepted, with a push to a token
    /// that no device has. [`Verdict::BadToken`] is the good answer: Apple got
    /// past the key and stopped at the token. Whether Apple also looked at the
    /// topic by then is not documented; a real push shows it.
    pub async fn check(&self, now_s: u64) -> Result<Reply> {
        let nobody = DeviceToken::parse(&"0".repeat(64)).map_err(crate::Error::PushKey)?;
        let push = Push {
            id: PushId::from_bytes([0; 16]),
            body: br#"{"aps":{}}"#.to_vec(),
            push_type: PushType::Alert,
            priority: Priority::WhenConvenient,
            collapse_id: None,
            expires_s: 0,
        };
        let limit = self.timing.attempt;
        Ok(self
            .attempt(self.environment(), &nobody, &push, now_s, limit)
            .await)
    }

    /// Replaces the provider token `refused` that Apple called old, and says
    /// whether another attempt has a newer one. Not more often than Apple
    /// allows: with a wrong host clock every new token is old again.
    fn renew(&self, refused: &str, now_s: u64) -> bool {
        let mut renewed = self
            .renewed_s
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let replaced = self
            .token
            .current(now_s)
            .is_ok_and(|current| current != refused);
        if replaced {
            return true;
        }
        if renewed.is_some_and(|last| now_s.abs_diff(last) < RENEW_S) {
            return false;
        }
        self.token.invalidate();
        *renewed = Some(now_s);
        true
    }
}

/// An error says whether the push may have reached Apple.
async fn exchange(mut requests: Requests, request: Request<Full<Bytes>>) -> Result<Reply, Cause> {
    requests.ready().await.map_err(|_| Cause::Connect)?;
    let response = requests.send_request(request).await.map_err(|error| {
        if error.is_canceled() {
            Cause::Connect
        } else {
            Cause::Broken
        }
    })?;
    Ok(read(response).await)
}

/// The status alone decides when the body cannot be read.
async fn read(response: Response<Incoming>) -> Reply {
    let status = response.status().as_u16();
    if status == 200 {
        return Reply::read(status, b"");
    }
    let body = Limited::new(response.into_body(), MAX_RESPONSE)
        .collect()
        .await
        .map(|body| body.to_bytes())
        .unwrap_or_default();
    Reply::read(status, &body)
}
