//! What became of an answer. The app server says that a request was answered
//! (`serverRequest/resolved`), but not by whom: the terminal may have been a
//! moment faster. What the agent does next tells it.
//!
//! - A refused call ends as `declined`, a few milliseconds later.
//! - A call that was allowed ends as `completed` or `failed`, but a long one
//!   only after a long time. That no refusal follows within [`QUIET`] shows
//!   that it runs.
//! - What a question was answered with is in the thread's file (`session_file`).
//! - Whether a network connection or input for a running program was allowed
//!   shows nowhere. Such an answer ends as unknown.

use serde_json::Value;
use std::time::Duration;
use yebisu_bell_core::desk::HandOver;

/// How long a refusal may take after the request was answered. Measured with
/// 0.180.0: 5 to 7 ms.
pub(super) const QUIET: Duration = Duration::from_millis(300);

/// What the agent asks permission for, as far as its end can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Call {
    /// The call itself.
    Whole,
    /// The same call once more, after a first run that has failed.
    Again,
    /// Something that a running call does.
    Within,
}

impl Call {
    pub(super) fn of(params: &Value) -> Self {
        let given = |name: &str| params.get(name).is_some_and(|value| !value.is_null());
        let kind = params.get("kind").and_then(Value::as_str);
        if given("networkApprovalContext") || !matches!(kind, None | Some("command")) {
            Self::Within
        } else if given("approvalId") {
            Self::Again
        } else {
            Self::Whole
        }
    }
}

/// What must be seen for the answer to count as taken.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Wanted {
    Runs,
    Refused {
        /// Whether a call that ran was certainly not refused.
        only: bool,
    },
    Said(Value),
    /// It will not show.
    Hidden,
}

/// How a call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Ran,
    Declined,
}

impl End {
    pub(super) fn of(status: &str) -> Option<Self> {
        match status {
            "completed" | "failed" => Some(Self::Ran),
            "declined" => Some(Self::Declined),
            _ => None,
        }
    }
}

impl Wanted {
    /// From the `result` that is about to be sent.
    pub(super) fn of(call: Call, result: &Value) -> Option<Self> {
        if let Some(answers) = result.get("answers") {
            return answers.is_object().then(|| Self::Said(result.clone()));
        }
        let decision = result.get("decision")?.as_str()?;
        Some(match (decision, call) {
            ("accept" | "decline", Call::Within) => Self::Hidden,
            ("accept", _) => Self::Runs,
            ("decline", call) => Self::Refused {
                only: call == Call::Whole,
            },
            _ => return None,
        })
    }

    /// What the end of the call shows, if anything.
    pub(super) fn judge(&self, end: End) -> Option<HandOver> {
        match (self, end) {
            (Self::Runs, End::Ran) | (Self::Refused { .. }, End::Declined) => {
                Some(HandOver::Applied)
            }
            (Self::Runs, End::Declined) | (Self::Refused { only: true }, End::Ran) => {
                Some(HandOver::Lost)
            }
            (Self::Refused { only: false }, End::Ran) | (Self::Said(_) | Self::Hidden, _) => None,
        }
    }

    /// What it shows that nothing followed for [`QUIET`].
    pub(super) fn after_quiet(&self) -> Option<HandOver> {
        match self {
            Self::Runs => Some(HandOver::Applied),
            Self::Hidden => Some(HandOver::Unknown),
            Self::Refused { .. } | Self::Said(_) => None,
        }
    }
}

#[cfg(test)]
#[path = "outcome_tests.rs"]
mod tests;
