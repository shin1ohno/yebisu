//! One attempt to hand one push to Apple.
//!
//! Adapted from the pinned fork's `crates/sheprd-apns/src/send.rs` (see
//! PROVENANCE.tsv). Changed: an attempt always ends in a [`Reply`], so every one
//! can be recorded; it can be called back until it leaves; and what certainly
//! did not arrive is sent again at once, within the same attempt.

use super::{
    Cause, Config, DeviceToken, Endpoint, Host, Priority, Push, PushType, Reply, Timing, Verdict,
    connect::Dialer,
    lane::{Lane, Stream},
    reply::BUSY,
};
use crate::Result;
use http_body_util::{BodyExt as _, Full, Limited};
use hyper::{Request, Response, body::Bytes, body::Incoming};
use sheprd_apns::ProviderToken;
use std::{
    error::Error as _,
    fmt,
    future::pending,
    pin::{Pin, pin},
    sync::{Mutex, PoisonError},
    time::Duration,
};
use tokio::time::{Instant, sleep_until, timeout_at};
use yebisu_bell_core::id::PushId;

/// The most of an error response read; Apple sends a short JSON reason.
const MAX_RESPONSE: usize = 4_096;
/// Apple refuses provider tokens that change more often than this.
const RENEW_S: u64 = 20 * 60;
/// Before a push that was refused unread is offered again.
const OFFER_AGAIN: Duration = Duration::from_millis(50);
/// What Apple says to a key that it made for its other environment only.
const OTHER_ENVIRONMENT: &str = "BadEnvironmentKeyIdInToken";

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

    /// Whether pushes to this environment make sense with this key. A key may be
    /// made for one of the two only, which Apple says when it is tried.
    pub fn serves(&self, environment: Host) -> bool {
        !self.lane(environment).refuses_key()
    }

    /// Sends `push` to `token` once, within `limit` or the attempt limit,
    /// whichever is shorter. `environment` is the device's, which is where its
    /// token is valid. `now_s` is wall time in seconds. When `stop` ends before
    /// the push has left this host, nothing is sent: [`Verdict::Skipped`].
    pub async fn attempt(
        &self,
        environment: Host,
        token: &DeviceToken,
        push: &Push,
        now_s: u64,
        limit: Duration,
        stop: impl Future<Output = ()>,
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
        let deadline = Instant::now() + limit.min(self.timing.attempt);
        let reply = self
            .carry(environment, &request, deadline, pin!(stop))
            .await;
        if reply.reason.as_deref() == Some(OTHER_ENVIRONMENT) {
            self.lane(environment).refuse_key();
        }
        if reply.verdict == Verdict::StaleKey && !self.renew(&bearer, now_s) {
            return Reply {
                verdict: Verdict::WrongClock,
                ..reply
            };
        }
        reply
    }

    /// Opens the connection to this environment, or finds it open. Sends nothing.
    pub async fn is_reachable(&self, environment: Host) -> bool {
        let opening = self.lane(environment).open(&self.dialer, environment);
        let opened = tokio::time::timeout(self.timing.attempt, opening).await;
        matches!(opened, Ok(Ok(_)))
    }

    /// Offers the request until the server has looked at it.
    async fn carry(
        &self,
        environment: Host,
        request: &Request<Full<Bytes>>,
        deadline: Instant,
        mut stop: Pin<&mut impl Future<Output = ()>>,
    ) -> Reply {
        let lane = self.lane(environment);
        // What the push waits for when the time is up.
        let mut waits_for = "timeout";
        loop {
            let entering = async {
                let connection = lane.open(&self.dialer, environment).await?;
                waits_for = BUSY;
                Ok(connection.enter().await)
            };
            let entered = tokio::select! {
                biased;
                () = &mut stop => return Reply::skipped(),
                () = sleep_until(deadline) => Err(waits_for),
                entered = entering => entered,
            };
            let stream = match entered {
                Ok(stream) => stream,
                Err(word) => return Reply::unreachable(Cause::Connect, word),
            };
            // From here on the push may arrive, so its end is awaited even if
            // the question closes: only Apple's answer tells what to do next.
            if let Some(stream) = stream {
                let exchange = exchange(&stream, request.clone());
                let lost = match timeout_at(deadline, exchange).await {
                    Ok(Ok(reply)) => return reply,
                    Ok(Err(lost)) => lost,
                    Err(_) => Lost::Silent,
                };
                if lost != Lost::Refused {
                    lane.give_up(stream.connection());
                }
                match lost {
                    Lost::Refused | Lost::Unsent => {}
                    Lost::Broken => return Reply::unreachable(Cause::Broken, "closed"),
                    Lost::Silent => return Reply::unreachable(Cause::Silent, "timeout"),
                }
            }
            tokio::select! {
                biased;
                () = &mut stop => return Reply::skipped(),
                () = sleep_until(deadline.min(Instant::now() + OFFER_AGAIN)) => {}
            }
        }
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
            .attempt(self.environment(), &nobody, &push, now_s, limit, pending())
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

/// Why a request got no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lost {
    /// Refused before the server looked at it. The connection is fine.
    Refused,
    /// The connection ended before the server looked at it.
    Unsent,
    /// The connection broke, and the server may have taken it.
    Broken,
    /// The server may have taken it.
    Silent,
}

impl From<hyper::Error> for Lost {
    fn from(error: hyper::Error) -> Self {
        // hyper's word for a request it still had in its hands.
        if error.is_canceled() {
            return Self::Unsent;
        }
        let http2 = error
            .source()
            .and_then(|source| source.downcast_ref::<h2::Error>())
            .filter(|error| error.is_remote());
        match http2 {
            Some(error) if error.reason() == Some(h2::Reason::REFUSED_STREAM) => Self::Refused,
            // A server that closes names the last stream it looked at, and only
            // later ones end with this error (RFC 9113, section 6.8).
            Some(error) if error.is_go_away() => Self::Unsent,
            _ => Self::Broken,
        }
    }
}

async fn exchange(stream: &Stream, request: Request<Full<Bytes>>) -> Result<Reply, Lost> {
    let response = stream.requests().send_request(request).await?;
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
