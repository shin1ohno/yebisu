//! What a device registered with `PUT /v1/push`, as the hub keeps it.

use crate::apns::{DeviceToken, Host};
use std::fmt;
use yebisu_bell_core::{id::DeviceId, trust::PublicKey};

/// One of the up to three tokens of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    Alert,
    /// Starts a Live Activity.
    ActivityStart,
    /// Updates and ends the one that runs.
    Activity,
}

/// The Live Activity that runs on a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveActivity {
    pub token: DeviceToken,
    /// Wall time of the hub when it first got this token. iOS ends an activity
    /// after eight hours, so an old one is replaced in time.
    pub since_ms: u64,
}

/// One device that can get pushes. A paired device without an alert token, such
/// as a watch that mirrors its iPhone, does not belong into the list.
#[derive(Clone, PartialEq, Eq)]
pub struct PushDevice {
    pub device: DeviceId,
    /// Where the device says its tokens are valid.
    pub environment: Host,
    /// Notices are sealed to this key. Whoever knows it can make a notice that
    /// opens, so it is no more public than a token.
    pub seal: PublicKey,
    pub alert: Option<DeviceToken>,
    pub activity_start: Option<DeviceToken>,
    pub activity: Option<LiveActivity>,
    /// When the device last registered. A token that Apple called dead is used
    /// again only if the device sent it again after that.
    pub registered_ms: u64,
}

impl PushDevice {
    pub(super) fn token(&self, kind: TokenKind) -> Option<&DeviceToken> {
        match kind {
            TokenKind::Alert => self.alert.as_ref(),
            TokenKind::ActivityStart => self.activity_start.as_ref(),
            TokenKind::Activity => self.activity.as_ref().map(|activity| &activity.token),
        }
    }
}

impl fmt::Debug for PushDevice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PushDevice")
            .field("device", &self.device)
            .field("environment", &self.environment)
            .field("alert", &self.alert.is_some())
            .field("activity_start", &self.activity_start.is_some())
            .field("activity", &self.activity.is_some())
            .finish_non_exhaustive()
    }
}
