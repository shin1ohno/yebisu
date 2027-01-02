//! The pairing code as a person sees it: a link, and that link as a QR code.

use super::pairing::TOKEN_TTL_MS;
use crate::{Error, Result};
use qrcode::{EcLevel, QrCode, render::unicode::Dense1x2};

/// Black on white, whatever colours the terminal uses.
const COLOURS: &str = "\x1b[38;5;16;48;5;231m";
const RESET: &str = "\x1b[0m";

/// What `yebisu-bell pair` shows. It opens the hub to whoever sees it in the
/// next minute, so it is printed once and never written anywhere.
#[derive(Clone)]
pub struct PairingCode {
    /// `https://ADDRESS:PORT/pair#t=TOKEN&fp=FINGERPRINT`. The secrets follow
    /// the `#`, so no server ever sees them in a request line.
    pub link: String,
    /// The link as a QR code of terminal text, with its colours.
    pub qr: String,
    /// The address in the link; the device learns the others after pairing.
    pub address: String,
    pub lifetime_ms: u64,
}

impl std::fmt::Debug for PairingCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PairingCode")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl PairingCode {
    pub(crate) fn new(address: &str, token: &str, fingerprint: &str) -> Result<Self> {
        let link = format!("{address}/pair#t={token}&fp={fingerprint}");
        let code = QrCode::with_error_correction_level(&link, EcLevel::M)
            .map_err(|_| Error::Refused("the pairing link does not fit a QR code"))?;
        let lines = code.render::<Dense1x2>().build();
        let qr = lines
            .lines()
            .map(|line| format!("{COLOURS}{line}{RESET}\n"))
            .collect();
        Ok(Self {
            link,
            qr,
            address: address.to_owned(),
            lifetime_ms: TOKEN_TTL_MS,
        })
    }
}
