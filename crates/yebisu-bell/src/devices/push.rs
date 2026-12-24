//! What a device registers so that Apple can reach it.

use super::{Device, DeviceKind};
use serde::{Deserialize, Deserializer, Serialize};
use yebisu_bell_core::{Error, id::DeviceId, trust::PublicKey};

/// Apple calls its tokens variable in length; today they are 32 to 80 bytes.
const TOKEN_HEX: std::ops::RangeInclusive<usize> = 32..=512;

/// Which of Apple's two services the app was signed for, named as in the
/// `aps-environment` entitlement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushEnvironment {
    Development,
    Production,
}

/// One token of Apple's push service, as hex. It becomes a part of a request
/// path, so nothing else is accepted.
#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ApnsToken(String);

impl ApnsToken {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let hex = TOKEN_HEX.contains(&text.len())
            && text.len().is_multiple_of(2)
            && text.bytes().all(|byte| byte.is_ascii_hexdigit());
        hex.then(|| Self(text.to_ascii_lowercase()))
            .ok_or(Error::Encoding("push token"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApnsToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ApnsToken(..)")
    }
}

impl<'de> Deserialize<'de> for ApnsToken {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Body of `PUT /v1/push`. It replaces what the device registered before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTokens {
    pub environment: PushEnvironment,
    /// For alerts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<ApnsToken>,
    /// Starts the Live Activity while the app is closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_start: Option<ApnsToken>,
    /// Updates the Live Activity that is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<ApnsToken>,
}

impl PushTokens {
    pub(super) fn all(&self) -> impl Iterator<Item = &ApnsToken> {
        [&self.alert, &self.activity_start, &self.activity]
            .into_iter()
            .flatten()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all().next().is_none()
    }

    pub(super) fn drop_token(&mut self, token: &ApnsToken) {
        for slot in [
            &mut self.alert,
            &mut self.activity_start,
            &mut self.activity,
        ] {
            if slot.as_ref() == Some(token) {
                *slot = None;
            }
        }
    }
}

/// What one device registered last, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    #[serde(flatten)]
    pub tokens: PushTokens,
    /// A token Apple called dead is worth another try only if the device sent
    /// it again after that.
    pub registered_ms: u64,
    /// When the activity token was new. iOS ends an activity after eight hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_since_ms: Option<u64>,
}

impl Registration {
    /// What follows on `before`; nothing when no token is left.
    pub(super) fn renew(before: Option<Self>, tokens: PushTokens, now_ms: u64) -> Option<Self> {
        let known = before.filter(|before| before.tokens.activity == tokens.activity);
        let since = known.and_then(|known| known.activity_since_ms);
        (!tokens.is_empty()).then(|| Self {
            activity_since_ms: tokens.activity.as_ref().map(|_| since.unwrap_or(now_ms)),
            tokens,
            registered_ms: now_ms,
        })
    }
}

/// Where and how one device is pushed to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub device: DeviceId,
    pub kind: DeviceKind,
    /// Notices are sealed to this key.
    pub seal: PublicKey,
    pub push: Registration,
}

impl PushTarget {
    /// `None` for a device that takes no alerts, such as a watch that shows
    /// those of its phone.
    pub(super) fn of(device: &Device) -> Option<Self> {
        Some(Self {
            device: device.device,
            kind: device.kind,
            seal: device.seal.clone(),
            push: device
                .push
                .clone()
                .filter(|push| push.tokens.alert.is_some())?,
        })
    }
}
