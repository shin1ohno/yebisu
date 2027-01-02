use serde::{Deserialize, Serialize};

use super::frame::{Frame, sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub push: String,
    /// `None` when the push did not open.
    pub question: Option<String>,
    pub event: String,
    pub at_ms: u64,
    pub opened: bool,
    pub surface: String,
}

/// One comparison of the device's clock with the hub's.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Clock {
    pub sent_ms: u64,
    pub hub_ms: u64,
    pub round_trip_ms: u64,
}

impl Clock {
    /// What has to be added to the device's time to get the hub's.
    pub fn offset_ms(&self) -> i64 {
        let device = self.sent_ms.saturating_add(self.round_trip_ms / 2);
        self.hub_ms
            .cast_signed()
            .saturating_sub(device.cast_signed())
    }

    pub fn error_ms(&self) -> u64 {
        self.round_trip_ms.div_ceil(2)
    }
}

/// The bytes a device signs for a batch: the hash covers the receipts array
/// exactly as it stands in the request body.
pub fn signed_bytes(hub: &[u8; 32], device: &[u8; 16], receipts: &[u8]) -> Vec<u8> {
    Frame::new("yebisu-bell-receipt-v1")
        .bytes(hub)
        .bytes(device)
        .bytes(&sha256(receipts))
        .done()
}
