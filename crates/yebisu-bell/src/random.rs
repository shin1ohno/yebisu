//! Fresh random values from the operating system. Everything that must not be
//! guessed or repeated comes from here, and nothing here falls back to a clock.

use crate::{Error, Result};
use yebisu_bell_core::id::{DeviceId, Epoch, PushId, QuestionId};

/// `N` bytes nobody can predict.
pub fn bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
    Ok(bytes)
}

/// The identifier of one run of this process.
pub fn epoch() -> Result<Epoch> {
    bytes().map(Epoch::from_bytes)
}

/// The identifier of one waiting episode; never derived from its content.
pub fn question() -> Result<QuestionId> {
    bytes().map(QuestionId::from_bytes)
}

/// The identifier of a device at pairing.
pub fn device() -> Result<DeviceId> {
    bytes().map(DeviceId::from_bytes)
}

/// The identifier of one push to one device.
pub fn push() -> Result<PushId> {
    bytes().map(PushId::from_bytes)
}
