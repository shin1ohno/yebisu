//! Paired devices, their sessions and the pairing codes.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use yebisu_bell_trial::Result;
use yebisu_bell_trial::wire::frame::{Frame, b64, hex, unb64, unhex};
use yebisu_bell_trial::wire::keys::{random, verify};

use crate::config::write;
use crate::mutant::Mutant;

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub everyday: String,
    pub presence: Option<String>,
    pub seal: String,
    pub token: Option<String>,
    pub revoked: bool,
}

pub struct Offer {
    pub token: String,
    pub until: Instant,
    pub claim: Option<Claim>,
}

#[derive(Clone)]
pub struct Claim {
    pub id: String,
    pub digits: String,
    pub device: Device,
    pub state: &'static str,
}

#[derive(Default)]
struct Inner {
    devices: BTreeMap<String, Device>,
    sessions: BTreeMap<String, String>,
    challenges: BTreeMap<String, String>,
    offer: Option<Offer>,
}

pub struct Devices {
    path: PathBuf,
    inner: Mutex<Inner>,
    mutant: Mutant,
}

impl Devices {
    pub fn load(path: PathBuf, mutant: Mutant) -> Self {
        let devices = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            inner: Mutex::new(Inner {
                devices,
                ..Inner::default()
            }),
            mutant,
        }
    }

    fn with<R>(&self, change: impl FnOnce(&mut Inner) -> R) -> R {
        change(&mut self.inner.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn save(&self) -> Result<()> {
        let bytes = self.with(|inner| serde_json::to_vec(&inner.devices))?;
        tokio::task::block_in_place(|| write(&self.path, &bytes))
    }

    pub fn get(&self, id: &str) -> Option<Device> {
        self.with(|inner| inner.devices.get(id).cloned())
            .filter(|device| !device.revoked || self.mutant.is("accepts-revoked"))
    }

    /// Devices that get pushes.
    pub fn listening(&self) -> Vec<Device> {
        self.with(|inner| inner.devices.values().cloned().collect::<Vec<_>>())
            .into_iter()
            .filter(|device| device.token.is_some())
            .filter(|device| !device.revoked || self.mutant.is("pushes-to-revoked"))
            .collect()
    }

    /// Apple refused this token. By now the device may have a new one, which
    /// must stay.
    pub fn drop_token(&self, id: &str, refused: &str) -> Result<()> {
        self.with(|inner| {
            if let Some(device) = inner.devices.get_mut(id)
                && (device.token.as_deref() == Some(refused) || self.mutant.is("drops-any-token"))
            {
                device.token = None;
            }
        });
        self.save()
    }

    pub fn set_token(&self, id: &str, token: Option<String>) -> Result<()> {
        self.with(|inner| {
            if let Some(device) = inner.devices.get_mut(id) {
                device.token = token;
            }
        });
        self.save()
    }

    pub fn revoke(&self, id: &str) -> Result<bool> {
        let found = self.with(|inner| {
            if !self.mutant.is("keeps-sessions") {
                inner.sessions.retain(|_, device| device != id);
            }
            inner
                .devices
                .get_mut(id)
                .map(|device| device.revoked = true)
                .is_some()
        });
        self.save()?;
        Ok(found)
    }

    pub fn challenge(&self, device: &str) -> Result<String> {
        let challenge = b64(&random::<32>()?);
        self.with(|inner| {
            inner
                .challenges
                .insert(challenge.clone(), device.to_owned())
        });
        Ok(challenge)
    }

    /// A session token when the signature over the challenge is right.
    pub fn open_session(
        &self,
        hub: &[u8; 32],
        device: &str,
        challenge: &str,
        signature: &str,
    ) -> Result<Option<String>> {
        let known = self.with(|inner| {
            if self.mutant.is("reuses-challenge") {
                inner.challenges.get(challenge).cloned()
            } else {
                inner.challenges.remove(challenge)
            }
        });
        let genuine = || {
            let id: [u8; 16] = unhex(device)?;
            let bytes = Frame::new("yebisu-bell-session-v1")
                .bytes(hub)
                .bytes(&id)
                .bytes(&unb64(challenge)?)
                .done();
            let key = unb64(&self.get(device)?.everyday)?;
            Some(verify(&key, &bytes, &unb64(signature)?))
        };
        if known.as_deref() != Some(device)
            || (genuine() != Some(true) && !self.mutant.is("session-unsigned"))
        {
            return Ok(None);
        }
        let token = b64(&random::<32>()?);
        self.with(|inner| inner.sessions.insert(token.clone(), device.to_owned()));
        Ok(Some(token))
    }

    /// The device behind a bearer token.
    pub fn session(&self, token: &str) -> Option<String> {
        self.with(|inner| inner.sessions.get(token).cloned())
    }

    pub fn offer(&self) -> Result<String> {
        let token = b64(&random::<16>()?);
        self.with(|inner| {
            inner.offer = Some(Offer {
                token: token.clone(),
                until: Instant::now() + Duration::from_secs(60),
                claim: None,
            });
        });
        Ok(token)
    }

    pub fn claim(&self, token: &str, device: Device) -> Result<Option<Claim>> {
        let id = hex(&random::<16>()?);
        let [a, b, c, d] = random::<4>()?;
        let digits = format!("{:06}", u32::from_be_bytes([a, b, c, d]) % 1_000_000);
        Ok(self.with(|inner| {
            let offer = inner.offer.as_mut()?;
            let again = offer.claim.is_some() && !self.mutant.is("reuses-pairing-token");
            let guessed = offer.token != token && !self.mutant.is("accepts-any-pairing-token");
            if guessed || again || offer.until < Instant::now() {
                return None;
            }
            let claim = Claim {
                id,
                digits,
                device,
                state: "waiting",
            };
            offer.claim = Some(claim.clone());
            Some(claim)
        }))
    }

    pub fn claimed(&self, id: Option<&str>) -> Option<Claim> {
        self.with(|inner| {
            let claim = inner.offer.as_ref()?.claim.clone()?;
            id.is_none_or(|id| id == claim.id).then_some(claim)
        })
    }

    pub fn decide(&self, yes: bool) -> Result<Option<Device>> {
        let yes = yes || self.mutant.is("pairs-without-consent");
        let device = self.with(|inner| {
            let claim = inner.offer.as_mut()?.claim.as_mut()?;
            claim.state = if yes { "approved" } else { "denied" };
            let device = claim.device.clone();
            if !yes {
                return None;
            }
            inner.devices.insert(device.id.clone(), device.clone());
            Some(device)
        });
        self.save()?;
        Ok(device)
    }
}
