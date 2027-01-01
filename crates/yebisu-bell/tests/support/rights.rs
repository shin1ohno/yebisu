//! The right of one device, for tests that hand an answer to a source.
#![allow(dead_code, clippy::unwrap_used)]

use p256::ecdsa::SigningKey;
use std::{collections::HashMap, sync::Arc};
use tokio::sync::watch;
use yebisu_bell::source::{Acts, Right};
use yebisu_bell_core::{
    id::DeviceId,
    trust::{DeviceKeys, PublicKey},
};

pub const DEVICE: DeviceId = DeviceId::from_bytes([2; 16]);

pub type Paired = watch::Sender<Arc<HashMap<DeviceId, DeviceKeys>>>;

/// A right, and the list of devices that it follows.
pub fn removable() -> (Paired, Right) {
    let key = SigningKey::from_slice(&[2; 32]).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    let keys = DeviceKeys {
        everyday: PublicKey::from_point(point.as_bytes()).unwrap(),
        presence: None,
    };
    let paired = watch::Sender::new(Arc::new(HashMap::from([(DEVICE, keys)])));
    let right = Right::of(&paired.subscribe(), &Acts::default(), DEVICE).unwrap();
    (paired, right)
}

/// One that lasts.
pub fn lasting() -> Right {
    removable().1
}

/// One whose device was removed after its answer had been accepted.
pub fn removed() -> Right {
    let (paired, right) = removable();
    paired.send_replace(Arc::default());
    right
}
