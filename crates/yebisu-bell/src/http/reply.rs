//! Request bodies and replies. Every refusal has the same shape, whoever asked
//! and whatever failed: `{"v":1,"error":"word"}`. A word never says more than
//! the caller already proved it may know.

use crate::{Error, auth, link};
use axum::{
    body::Body,
    http::{
        HeaderValue, StatusCode,
        header::{
            CACHE_CONTROL, CONNECTION, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY,
            RETRY_AFTER, X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::time::Duration;
pub(crate) use yebisu_bell_core::MAX_JSON;

/// Bytes of a complete evidence, a list of changes or a terminal screen as JSON,
/// which may write a line feed or a quote as two. Everything else has
/// [`MAX_JSON`].
pub(crate) const MAX_LONG: usize = 12 * 1024 * 1024 / 10;

pub(crate) type Reply = Result<Response, Refusal>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    status: StatusCode,
    word: &'static str,
    retry_ms: Option<u64>,
}

impl Refusal {
    pub(crate) const MALFORMED: Self = Self::new(StatusCode::BAD_REQUEST, "malformed");
    pub(crate) const NEEDS_PRESENCE: Self = Self::new(StatusCode::FORBIDDEN, "needs_presence");
    pub(crate) const NOT_FOUND: Self = Self::new(StatusCode::NOT_FOUND, "not_found");
    pub(crate) const REPEATED: Self = Self::new(StatusCode::CONFLICT, "repeated");
    pub(crate) const TOO_LARGE: Self = Self::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large");
    pub(crate) const TOO_SLOW: Self = Self::new(StatusCode::REQUEST_TIMEOUT, "too_slow");
    pub(crate) const UNAUTHORIZED: Self = Self::new(StatusCode::UNAUTHORIZED, "unauthorized");
    const INTERNAL: Self = Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal");

    const fn new(status: StatusCode, word: &'static str) -> Self {
        Self {
            status,
            word,
            retry_ms: None,
        }
    }

    /// For refusals the router makes itself, such as an unknown path.
    fn of(status: StatusCode) -> Self {
        match status {
            StatusCode::NOT_FOUND => Self::NOT_FOUND,
            StatusCode::METHOD_NOT_ALLOWED => Self::new(status, "not_allowed"),
            _ if status.is_client_error() => Self::MALFORMED,
            _ => Self::INTERNAL,
        }
    }
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        use StatusCode as Http;
        match error {
            Error::Auth(refused) => refused.into(),
            Error::Core(_) => Self::MALFORMED,
            // Only a revocation in the middle of a call leads here.
            Error::NotFound("device") => Self::UNAUTHORIZED,
            Error::NotFound(_) => Self::NOT_FOUND,
            Error::HostUnreachable => Self::new(Http::SERVICE_UNAVAILABLE, "host_unreachable"),
            Error::Unsupported(_) => Self::new(Http::CONFLICT, "unsupported"),
            Error::Refused(_) => Self::new(Http::CONFLICT, "refused"),
            Error::Busy | Error::Stopped(_) => Self::new(Http::SERVICE_UNAVAILABLE, "busy"),
            Error::Undecided => Self::new(Http::GATEWAY_TIMEOUT, "undecided"),
            // The terminal server or Git of the host answered badly or not at all.
            Error::Herdr(_) | Error::Link(link::Error::FarTerminal) => {
                Self::new(Http::BAD_GATEWAY, "terminal_unavailable")
            }
            Error::Changes(_) | Error::Link(link::Error::FarChanges) => {
                Self::new(Http::BAD_GATEWAY, "changes_unavailable")
            }
            Error::Certificates(_)
            | Error::Codex(_)
            | Error::Command { .. }
            | Error::File { .. }
            | Error::Link(_)
            | Error::Listen { .. }
            | Error::Program(_)
            | Error::PushKey(_)
            | Error::Random
            | Error::Settings { .. }
            | Error::Tls(_)
            | Error::TrialEndpoint => Self::INTERNAL,
        }
    }
}

impl From<auth::Error> for Refusal {
    fn from(refused: auth::Error) -> Self {
        use StatusCode as Http;
        use auth::Error as Auth;
        match refused {
            Auth::AlreadyClaimed => Self::new(Http::CONFLICT, "pairing_used"),
            Auth::ExpiredToken => Self::new(Http::GONE, "pairing_expired"),
            Auth::InvalidToken => Self::new(Http::FORBIDDEN, "pairing_invalid"),
            Auth::NeedsPresence => Self::NEEDS_PRESENCE,
            Auth::RateLimited { retry_ms } => Self {
                retry_ms: Some(retry_ms),
                ..Self::new(Http::TOO_MANY_REQUESTS, "slow_down")
            },
            Auth::Unauthorized => Self::UNAUTHORIZED,
            Auth::UnknownClaim => Self::NOT_FOUND,
            Auth::CodeMismatch | Auth::NoAddress | Auth::NotClaimed => Self::INTERNAL,
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let body = format!("{{\"v\":1,\"error\":\"{}\"}}", self.word);
        let mut response = (self.status, body).into_response();
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, JSON);
        if let Some(retry_ms) = self.retry_ms {
            headers.insert(
                RETRY_AFTER,
                HeaderValue::from(retry_ms.div_ceil(1_000).max(1)),
            );
        }
        if matches!(self.word, "too_large" | "too_slow") {
            // The rest of the body is still on its way; do not read it.
            headers.insert(CONNECTION, HeaderValue::from_static("close"));
        }
        response
    }
}

const JSON: HeaderValue = HeaderValue::from_static("application/json");

/// A reply of at most `limit` bytes.
pub(crate) fn json(value: &impl Serialize, limit: usize) -> Reply {
    let body = serde_json::to_vec(value).map_err(|_| Refusal::INTERNAL)?;
    if body.len() > limit {
        return Err(Refusal::new(StatusCode::BAD_GATEWAY, "too_large"));
    }
    Ok(([(CONTENT_TYPE, JSON)], body).into_response())
}

/// Reads a whole body within its limits of size and time.
pub(crate) async fn read(body: Body, limit: Duration) -> Result<Vec<u8>, Refusal> {
    use axum::body::HttpBody as _;
    if body.size_hint().lower() > MAX_JSON as u64 {
        return Err(Refusal::TOO_LARGE);
    }
    let bytes = tokio::time::timeout(limit, axum::body::to_bytes(body, MAX_JSON))
        .await
        .map_err(|_| Refusal::TOO_SLOW)?;
    // It also fails when the peer hangs up, which then nobody reads.
    bytes.map(Into::into).map_err(|_| Refusal::TOO_LARGE)
}

pub(crate) fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Refusal> {
    serde_json::from_slice(body).map_err(|_| Refusal::MALFORMED)
}

/// Parses a body whose type does not look at the version itself. The contract
/// refuses a `v` other than 1 everywhere; most bodies need not have one.
pub(crate) fn parse_versioned<T: DeserializeOwned>(body: &[u8]) -> Result<T, Refusal> {
    #[derive(Deserialize)]
    struct Version {
        v: Option<u64>,
    }
    match parse(body)? {
        Version { v: None | Some(1) } => parse(body),
        Version { v: Some(_) } => Err(Refusal::MALFORMED),
    }
}

/// Runs over every reply, the router's own included.
pub(crate) async fn harden(response: Response) -> Response {
    let failed = response.status().is_client_error() || response.status().is_server_error();
    let mut response = if failed && response.headers().get(CONTENT_TYPE) != Some(&JSON) {
        Refusal::of(response.status()).into_response()
    } else {
        response
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (CACHE_CONTROL, "no-store"),
        (
            CONTENT_SECURITY_POLICY,
            "default-src 'none'; frame-ancestors 'none'",
        ),
        (REFERRER_POLICY, "no-referrer"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}
