//! What a device reports about the pushes it got. Receipts are half of the
//! one-by-one comparison, so a batch is signed, and its times are converted
//! with a clock offset whose error is recorded beside it.

use crate::{
    Error, Result,
    answer::surface,
    framed::{self, Framed, RECEIPT},
    id::{DeviceId, HostId, PushId, QuestionId},
    record::{Event, Seen},
    trust::{self, DeviceKeys},
};
use p256::ecdsa::SigningKey;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// Receipts in one batch. A device with more sends another batch.
pub const MAX_RECEIPTS: usize = 256;
/// Bytes of one batch: the limit of every JSON body of the phone-facing API.
pub const MAX_BATCH: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub push: PushId,
    /// `None` when the push could not be opened.
    #[serde(default)]
    pub question: Option<QuestionId>,
    pub event: Seen,
    /// On the device's clock.
    pub at_ms: u64,
    pub opened: bool,
    pub surface: String,
}

/// One comparison of the device's clock with the hub's, made by the device at
/// its last contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockSample {
    /// The device's clock when it asked.
    pub sent_ms: u64,
    /// The hub's clock when it replied.
    pub hub_ms: u64,
    pub round_trip_ms: u64,
}

impl ClockSample {
    /// What to add to the device's clock to get the hub's.
    ///
    /// The hub replied at some moment between asking and hearing. The middle is
    /// the best guess, and half the round trip is the most it can be wrong.
    pub fn offset_ms(&self) -> Result<i64> {
        let middle = i128::from(self.sent_ms) + i128::from(self.round_trip_ms / 2);
        i64::try_from(i128::from(self.hub_ms) - middle).map_err(|_| Error::Size("clock"))
    }

    pub const fn error_ms(&self) -> u64 {
        self.round_trip_ms.div_ceil(2)
    }
}

#[derive(Serialize, Deserialize)]
struct Wire<'a> {
    v: u8,
    device: DeviceId,
    /// Kept as the text that was sent: the signature covers these bytes, so
    /// nobody has to agree on how JSON is written.
    #[serde(borrow)]
    receipts: &'a RawValue,
    clock: ClockSample,
    signature: String,
}

/// A batch within its limits. Nothing in it may be believed before
/// [`ReceiptBatch::accept`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptBatch {
    pub device: DeviceId,
    receipts: Vec<Receipt>,
    clock: ClockSample,
    content: [u8; 32],
    signature: String,
}

impl ReceiptBatch {
    pub fn from_json(json: &[u8]) -> Result<Self> {
        if json.len() > MAX_BATCH {
            return Err(Error::Size("receipts"));
        }
        let wire: Wire<'_> = serde_json::from_slice(json).map_err(|_| Error::Json)?;
        if wire.v != 1 {
            return Err(Error::Version);
        }
        let raw = wire.receipts.get();
        let receipts: Vec<Receipt> = serde_json::from_str(raw).map_err(|_| Error::Json)?;
        if receipts.len() > MAX_RECEIPTS {
            return Err(Error::Size("receipts"));
        }
        for receipt in &receipts {
            surface(&receipt.surface)?;
        }
        wire.clock.offset_ms()?;
        Ok(Self {
            device: wire.device,
            receipts,
            clock: wire.clock,
            content: framed::sha256(raw.as_bytes()),
            signature: wire.signature,
        })
    }

    /// Checks the signature and turns the receipts into lines for the record,
    /// in the order the device wrote them. `keys` are those of [`Self::device`].
    pub fn accept(self, hub: &HostId, keys: &DeviceKeys) -> Result<Vec<Event>> {
        keys.everyday.verify(
            &signed_bytes(hub, &self.device, &self.content),
            &self.signature,
        )?;
        let offset_ms = self.clock.offset_ms()?;
        let error_ms = self.clock.error_ms();
        let device = self.device;
        Ok(self
            .receipts
            .into_iter()
            .map(|receipt| Event::Receipt {
                push: receipt.push,
                question: receipt.question,
                device,
                seen: receipt.event,
                device_ms: receipt.at_ms,
                offset_ms,
                error_ms,
                opened: receipt.opened,
                surface: receipt.surface,
            })
            .collect())
    }
}

/// The bytes a device signs with its `everyday` key; `content` is the SHA-256
/// of the `receipts` array from `[` to `]` exactly as it is sent.
pub fn signed_bytes(hub: &HostId, device: &DeviceId, content: &[u8; 32]) -> Vec<u8> {
    Framed::new(RECEIPT)
        .bytes(hub.as_bytes())
        .bytes(device.as_bytes())
        .bytes(content)
        .finish()
}

/// Writes a batch as a device does; the test page and the tests play devices.
pub fn batch(
    hub: &HostId,
    device: DeviceId,
    receipts: &[Receipt],
    clock: ClockSample,
    everyday: &SigningKey,
) -> Result<Vec<u8>> {
    let raw = serde_json::value::to_raw_value(receipts).map_err(|_| Error::Json)?;
    let content = framed::sha256(raw.get().as_bytes());
    serde_json::to_vec(&Wire {
        v: 1,
        device,
        receipts: &raw,
        clock,
        signature: trust::sign(everyday, &signed_bytes(hub, &device, &content)),
    })
    .map_err(|_| Error::Json)
}
