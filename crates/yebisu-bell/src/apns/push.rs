//! One push and the request that carries it.
//!
//! Adapted from the pinned fork's `crates/sheprd-apns/src/send.rs` (see
//! PROVENANCE.tsv). Added: `apns-id` and `apns-expiration`.

use http_body_util::Full;
use hyper::{
    Request,
    body::Bytes,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
    http,
};
use secrecy::ExposeSecret as _;
use sheprd_apns::{Config, DeviceToken, Host};
use std::fmt;
use yebisu_bell_core::id::PushId;

/// The largest payload Apple takes for these push types.
pub const MAX_PAYLOAD: usize = 4_096;
/// The longest `apns-collapse-id`.
pub const MAX_COLLAPSE_ID: usize = 64;

/// `apns-priority`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// 5: the system picks a moment that saves power. Free of the budget that
    /// limits urgent Live Activity updates.
    WhenConvenient,
    /// 10: at once.
    Now,
}

impl Priority {
    pub const fn header(self) -> &'static str {
        match self {
            Self::WhenConvenient => "5",
            Self::Now => "10",
        }
    }
}

/// `apns-push-type`, which also picks the topic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushType {
    Alert,
    LiveActivity,
}

impl PushType {
    pub const fn header(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::LiveActivity => "liveactivity",
        }
    }

    fn topic(self, config: &Config) -> String {
        match self {
            Self::Alert => config.topic.clone(),
            Self::LiveActivity => config.live_activity_topic(),
        }
    }
}

/// A finished payload and its headers. Every attempt sends the same bytes under
/// the same identifier, so a device that gets two copies can tell.
#[derive(Clone, PartialEq, Eq)]
pub struct Push {
    pub id: PushId,
    pub body: Vec<u8>,
    pub push_type: PushType,
    pub priority: Priority,
    /// A newer push with the same value replaces the older one on the device.
    pub collapse_id: Option<String>,
    /// Seconds since the Unix epoch after which Apple stops trying to deliver.
    pub expires_s: u64,
}

impl fmt::Debug for Push {
    /// The body is sealed, but a log is no place for it either.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Push")
            .field("id", &self.id)
            .field("push_type", &self.push_type)
            .field("priority", &self.priority)
            .field("bytes", &self.body.len())
            .field("expires_s", &self.expires_s)
            .finish_non_exhaustive()
    }
}

impl Push {
    /// Whether Apple would refuse the push for its size alone.
    pub(super) fn fits(&self) -> bool {
        self.body.len() <= MAX_PAYLOAD
            && self
                .collapse_id
                .as_ref()
                .is_none_or(|id| (1..=MAX_COLLAPSE_ID).contains(&id.len()))
    }

    /// The request for this push to `token`, authorized by `bearer`.
    pub(super) fn request(
        &self,
        config: &Config,
        environment: Host,
        token: &DeviceToken,
        bearer: &str,
    ) -> http::Result<Request<Full<Bytes>>> {
        // Sensitive: hidden from Debug, and never put into the shared
        // compression table, as Apple asks.
        let mut authorization = HeaderValue::try_from(format!("bearer {bearer}"))?;
        authorization.set_sensitive(true);
        let mut request = Request::post(format!(
            "https://{}/3/device/{}",
            environment.name(),
            token.expose_secret()
        ))
        .header(AUTHORIZATION, authorization)
        .header(CONTENT_TYPE, "application/json")
        .header("apns-id", self.id.uuid())
        .header("apns-push-type", self.push_type.header())
        .header("apns-topic", self.push_type.topic(config))
        .header("apns-priority", self.priority.header())
        .header("apns-expiration", self.expires_s);
        if let Some(id) = &self.collapse_id {
            request = request.header("apns-collapse-id", id);
        }
        request.body(Full::new(Bytes::from(self.body.clone())))
    }
}
