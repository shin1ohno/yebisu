//! What a device registers so that Apple can reach it.

use super::{Device, DeviceKind};
use crate::{
    apns::{DeviceToken, Host},
    push::{LiveActivity, PushDevice},
};
use serde::{Deserialize, Serialize};

/// Which of Apple's two services the app was signed for, named as in the
/// `aps-environment` entitlement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushEnvironment {
    Development,
    Production,
}

impl From<PushEnvironment> for Host {
    fn from(environment: PushEnvironment) -> Self {
        match environment {
            PushEnvironment::Development => Self::Sandbox,
            PushEnvironment::Production => Self::Production,
        }
    }
}

/// Body of `PUT /v1/push`. It replaces what the device registered before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTokens {
    pub environment: PushEnvironment,
    /// For alerts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<DeviceToken>,
    /// Starts the Live Activity while the app is closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_start: Option<DeviceToken>,
    /// Updates the Live Activity that is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<DeviceToken>,
}

impl PushTokens {
    pub(super) fn all(&self) -> impl Iterator<Item = &DeviceToken> {
        [&self.alert, &self.activity_start, &self.activity]
            .into_iter()
            .flatten()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all().next().is_none()
    }

    pub(super) fn drop_token(&mut self, token: &DeviceToken) {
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

/// What the push side knows of `device`. `None` for a watch that shows the
/// notices of its phone; a phone or tablet without a token is listed, because
/// the record has to say that it could not be told.
pub(super) fn push_device(device: &Device) -> Option<PushDevice> {
    let alone = PushDevice {
        device: device.device,
        environment: Host::Production,
        seal: device.seal.clone(),
        alert: None,
        activity_start: None,
        activity: None,
        registered_ms: 0,
    };
    let Some(push) = &device.push else {
        return (device.kind != DeviceKind::Watch).then_some(alone);
    };
    let tokens = &push.tokens;
    let token = tokens.activity.clone();
    (device.kind != DeviceKind::Watch || tokens.alert.is_some()).then(|| PushDevice {
        environment: tokens.environment.into(),
        alert: tokens.alert.clone(),
        activity_start: tokens.activity_start.clone(),
        activity: token.map(|token| LiveActivity {
            token,
            since_ms: push.activity_since_ms.unwrap_or(push.registered_ms),
        }),
        registered_ms: push.registered_ms,
        ..alone
    })
}
