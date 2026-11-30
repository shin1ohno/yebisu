//! Why a settings read cannot start, as fixed strings. Nothing here dials.
use super::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Availability {
    Disconnected,
    /// No retained key and pins from this connection (also every Herdr 1 bridge).
    CredentialUnavailable,
    UnsupportedIdentityFence,
    UnsupportedTeardownFence,
    UnsupportedReader,
    UnknownPath,
    Failed,
}

impl Availability {
    /// The fixed reason for `error`, if it is a reason to not start a read.
    pub(crate) fn of(error: &Error) -> Self {
        match error {
            Error::CredentialUnavailable => Self::CredentialUnavailable,
            Error::UnsupportedIdentityFence | Error::Exhausted => Self::UnsupportedIdentityFence,
            Error::UnsupportedTeardownFence => Self::UnsupportedTeardownFence,
            Error::UnsupportedReader => Self::UnsupportedReader,
            Error::UnknownPath | Error::UnsafePath => Self::UnknownPath,
            _ => Self::Failed,
        }
    }

    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Disconnected => "Disconnected — host settings unavailable",
            Self::CredentialUnavailable => {
                "Unavailable — this connection cannot authorize a read-only settings request"
            }
            Self::UnsupportedIdentityFence => {
                "Unavailable — the connection's credential or trust state cannot be fenced"
            }
            Self::UnsupportedTeardownFence => {
                "Unavailable — an earlier read did not end provably; restart the app"
            }
            Self::UnsupportedReader => "Unavailable — the settings reader is not approved here",
            Self::UnknownPath => "Unavailable — no settings file path is recorded for this host",
            Self::Failed => "Unavailable — the settings read did not start",
        }
    }
}

#[cfg(test)]
#[path = "availability_tests.rs"]
mod tests;
