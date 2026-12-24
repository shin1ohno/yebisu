use serde::{Deserialize, Serialize};

use super::frame::{Frame, sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub push: String,
    pub question: String,
    pub event: String,
    pub at_ms: u64,
    pub opened: bool,
    pub surface: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clock {
    pub sent_ms: u64,
    pub hub_ms: u64,
    pub round_trip_ms: u64,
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
