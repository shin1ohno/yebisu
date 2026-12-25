//! Carries what the hub learns to the push side, and keeps what Apple says about
//! the key and the tokens for `yebisu-bell status`.

use crate::{
    Result,
    clock::SharedClock,
    devices::{Device, DeviceKind},
    hub::HubEvent,
    push::{Fleet, PushNews, Pushes, TokenKind},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::{mpsc, oneshot, watch};
use yebisu_bell_core::{fleet::State, id::DeviceId};

/// Runs until `end` fires or the hub is gone, and has passed on everything the
/// hub had said by then. An error means that nobody is told anything any more.
pub(super) async fn announce(
    mut news: mpsc::Receiver<HubEvent>,
    mut state: watch::Receiver<Arc<State>>,
    pushes: Pushes,
    mut end: oneshot::Receiver<()>,
) -> Result<()> {
    loop {
        tokio::select! {
            event = news.recv() => match event {
                Some(event) => tell(&pushes, event).await?,
                None => return Ok(()),
            },
            changed = state.changed() => match changed {
                Ok(()) => {
                    let hosts = state.borrow_and_update().hosts.clone();
                    pushes.counts(Fleet::new(Arc::new(hosts)));
                }
                Err(_) => return Ok(()),
            },
            _ = &mut end => {
                while let Ok(event) = news.try_recv() {
                    tell(&pushes, event).await?;
                }
                return Ok(());
            }
        }
    }
}

async fn tell(pushes: &Pushes, event: HubEvent) -> Result<()> {
    match event {
        HubEvent::Asked {
            card,
            held,
            repeats,
        } => match repeats {
            Some(earlier) => pushes.asked_again(Arc::from(card), held, earlier).await,
            None => pushes.asked(Arc::from(card), held).await,
        },
        HubEvent::Closed {
            question, reason, ..
        } => pushes.closed(question, reason).await,
    }
}

/// Whether one device can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    Ok,
    /// The app never registered with Apple, or lost the permission to notify.
    NoToken,
    /// Apple called the token dead. Opening the app on the device renews it.
    TokenGone,
    /// The app was built for Apple's other push service than the device said,
    /// or Apple does not know the token there. Opening the app may help.
    WrongEnvironment,
    /// A watch that shows the notices of its iPhone.
    ViaPhone,
}

#[derive(Debug, Default)]
struct Known {
    /// The last word about a device's alert token, and when.
    alerts: HashMap<DeviceId, (Reach, u64)>,
    /// Where Apple's last word was a refusal of the push itself.
    refused: HashMap<(DeviceId, TokenKind), Refused>,
}

/// Apple refuses the pushes themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    /// Apple's word for it.
    pub reason: Option<String>,
    pub at_ms: u64,
}

/// What `status` says about pushes.
#[derive(Debug, Default)]
pub(crate) struct Health(Mutex<Known>);

impl Health {
    pub(super) fn heard(&self, news: PushNews, now_ms: u64) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut alert = |device, token, reach| {
            // The activity's tokens come and go; only alerts bring a question.
            if token == TokenKind::Alert {
                known.alerts.insert(device, (reach, now_ms));
            }
        };
        match news {
            PushNews::TokenGone { device, token, .. } => alert(device, token, Reach::TokenGone),
            // It works all the same, in the other environment.
            PushNews::WrongEnvironment { .. } => {}
            PushNews::TokenUnclear { device, token } => {
                alert(device, token, Reach::WrongEnvironment);
            }
            PushNews::Refused {
                device,
                token,
                reason,
            } => {
                let at_ms = now_ms;
                let refused = Refused { reason, at_ms };
                known.refused.insert((device, token), refused);
            }
            PushNews::TakenAgain { device, token } => {
                known.refused.remove(&(device, token));
            }
        }
    }

    /// The newest refusal that is still the last word about pushes of its kind to
    /// one of `devices`.
    pub(crate) fn refused(&self, devices: &[Device]) -> Option<Refused> {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let paired = |id: &DeviceId| devices.iter().any(|one| &one.device == id);
        known.refused.retain(|(device, _), _| paired(device));
        let newest = known.refused.values().max_by_key(|refused| refused.at_ms);
        newest.cloned()
    }

    pub(crate) fn reach(&self, device: &Device) -> Reach {
        let Some(push) = device
            .push
            .as_ref()
            .filter(|push| push.tokens.alert.is_some())
        else {
            return match device.kind {
                DeviceKind::Watch => Reach::ViaPhone,
                DeviceKind::Phone | DeviceKind::Tablet => Reach::NoToken,
            };
        };
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // What was said about an earlier registration says nothing about this one.
        known
            .alerts
            .get(&device.device)
            .filter(|(_, at_ms)| *at_ms >= push.registered_ms)
            .map_or(Reach::Ok, |(reach, _)| *reach)
    }
}

/// Listens to the push side until it ends.
pub(super) async fn listen(
    mut news: mpsc::Receiver<PushNews>,
    health: Arc<Health>,
    clock: SharedClock,
) {
    while let Some(news) = news.recv().await {
        health.heard(news, clock.wall_ms());
    }
}

#[cfg(test)]
mod tests;
