//! What the unit tests share.

#![allow(clippy::unwrap_used)]

use crate::source::{Acts, Right};
use p256::ecdsa::SigningKey;
use std::{collections::HashMap, fs::Permissions, os::unix::fs::PermissionsExt as _, sync::Arc};
use tokio::sync::watch;
use yebisu_bell_core::{
    id::DeviceId,
    trust::{DeviceKeys, PublicKey},
};

/// A directory that may be a state directory: nobody else may enter it.
pub(crate) fn private_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        // The system's own folder is too long for a socket's address on macOS.
        .tempdir_in("/tmp")
        .unwrap()
}

/// Two paired devices, whose rights go with the list.
pub(crate) struct Paired {
    pub(crate) list: watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>,
    pub(crate) acts: Acts,
}

impl Paired {
    pub(crate) const DEVICE: DeviceId = DeviceId::from_bytes([1; 16]);
    pub(crate) const OTHER: DeviceId = DeviceId::from_bytes([2; 16]);

    pub(crate) fn new() -> Self {
        let keys = |seed: u8| {
            let key = SigningKey::from_slice(&[seed; 32]).unwrap();
            let point = key.verifying_key().to_sec1_point(false);
            DeviceKeys {
                everyday: PublicKey::from_point(point.as_bytes()).unwrap(),
                presence: None,
            }
        };
        let all = HashMap::from([(Self::DEVICE, keys(1)), (Self::OTHER, keys(2))]);
        Self {
            list: watch::Sender::new(Arc::new(all)),
            acts: Acts::default(),
        }
    }

    pub(crate) fn right(&self, device: DeviceId) -> Right {
        Right::of(&self.list.subscribe(), &self.acts, device).unwrap()
    }

    pub(crate) fn remove(&self, device: DeviceId) {
        self.list.send_modify(|all| {
            Arc::make_mut(all).remove(&device);
        });
    }

    /// Whether nothing is under way for a removed device after `wait`.
    pub(crate) async fn rests(&self, wait: std::time::Duration) -> bool {
        let roster = self.list.subscribe();
        let rest = self.acts.rest(&roster);
        tokio::time::timeout(wait, rest).await.is_ok()
    }
}
