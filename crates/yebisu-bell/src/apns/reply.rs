//! What one attempt came to.
//!
//! Adapted from the pinned fork's `crates/sheprd-apns/src/send.rs` (see
//! PROVENANCE.tsv). Changed: Apple's reason is always kept; a token that Apple
//! calls bad is not the same as one it calls gone, because a good token used in
//! the wrong environment is also called bad; no answer is a reply too, and so is
//! a push that was called back before it left.

use serde::Deserialize;
use yebisu_bell_core::record::PushStatus;

/// The reason when a connection had no free stream in time.
pub(super) const BUSY: &str = "busy";
/// The longest reason word kept. Apple's longest is about thirty characters.
const MAX_REASON: usize = 64;

/// Why no answer came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// There was no connection or no free stream on it, or Apple refused the
    /// stream unread. The push certainly did not arrive.
    Connect,
    /// The connection broke after the push was handed to it.
    Broken,
    /// Nothing came back in time.
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Apple took it. This does not mean it arrived.
    Accepted,
    /// The token was valid once and is dead now.
    Gone,
    /// Not a token of this environment: dead, or from the other one.
    BadToken,
    /// Too many pushes.
    Limited,
    /// Apple's side failed.
    Down,
    /// Apple called the provider token old, and a fresh one is ready.
    StaleKey,
    /// Apple called even a fresh provider token old: this host's clock is wrong.
    WrongClock,
    /// Any other refusal; repeating the same push cannot help.
    Refused,
    Unreachable(Cause),
    /// Called back before anything of it left this host.
    Skipped,
}

/// The result of one attempt, ready for the host record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub verdict: Verdict,
    /// Apple's reason word, or one lower-case word of ours when Apple gave none.
    pub reason: Option<String>,
}

#[derive(Deserialize)]
struct Body {
    reason: String,
}

impl Reply {
    pub(super) fn unreachable(cause: Cause, word: &str) -> Self {
        Self {
            verdict: Verdict::Unreachable(cause),
            reason: Some(word.to_owned()),
        }
    }

    /// A push this program could not even build a request for.
    pub(super) fn refused(word: &str) -> Self {
        Self {
            verdict: Verdict::Refused,
            reason: Some(word.to_owned()),
        }
    }

    pub(super) fn skipped() -> Self {
        Self {
            verdict: Verdict::Skipped,
            reason: Some("closed".to_owned()),
        }
    }

    /// Apple's answer, from its status and JSON body.
    pub fn read(status: u16, body: &[u8]) -> Self {
        if status == 200 {
            return Self {
                verdict: Verdict::Accepted,
                reason: None,
            };
        }
        let reason = serde_json::from_slice::<Body>(body)
            .ok()
            .map(|body| body.reason)
            .filter(|reason| {
                (1..=MAX_REASON).contains(&reason.len())
                    && reason.bytes().all(|byte| byte.is_ascii_alphanumeric())
            });
        let verdict = match (status, reason.as_deref()) {
            (410, _) => Verdict::Gone,
            (400, Some("BadDeviceToken")) => Verdict::BadToken,
            (403, Some("ExpiredProviderToken")) => Verdict::StaleKey,
            (429, _) => Verdict::Limited,
            (500.., _) => Verdict::Down,
            _ => Verdict::Refused,
        };
        Self {
            verdict,
            reason: Some(reason.unwrap_or_else(|| format!("http{status}"))),
        }
    }

    /// Whether the same push may be tried again right away.
    pub fn may_repeat(&self) -> bool {
        matches!(
            self.verdict,
            Verdict::Limited | Verdict::Down | Verdict::StaleKey | Verdict::Unreachable(_)
        )
    }

    /// Whether a push about the same thing may succeed some time from now.
    pub fn may_work_later(&self) -> bool {
        self.may_repeat() || self.verdict == Verdict::WrongClock
    }

    /// Whether the device may have the push. No answer after sending counts,
    /// because Apple may have taken it.
    pub fn may_have_arrived(&self) -> bool {
        matches!(
            self.verdict,
            Verdict::Accepted | Verdict::Unreachable(Cause::Broken | Cause::Silent)
        )
    }

    /// Whether no connection could be opened, so another network would help.
    pub fn had_no_way(&self) -> bool {
        // "busy" had a connection and no free place on it.
        self.verdict == Verdict::Unreachable(Cause::Connect) && self.reason.as_deref() != Some(BUSY)
    }

    pub fn status(&self) -> PushStatus {
        match self.verdict {
            Verdict::Accepted => PushStatus::Accepted,
            Verdict::Gone => PushStatus::Gone,
            Verdict::Limited => PushStatus::Limited,
            Verdict::BadToken
            | Verdict::Down
            | Verdict::StaleKey
            | Verdict::WrongClock
            | Verdict::Refused => PushStatus::Rejected,
            Verdict::Unreachable(_) => PushStatus::Unreachable,
            Verdict::Skipped => PushStatus::Skipped,
        }
    }
}
