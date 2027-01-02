//! What the demo tests share: a small terminal screen, and a client that
//! holds the demo to the rules of the pinned `sheprd-core-client`.
#![allow(dead_code)]

pub mod peer;
pub mod screen;

use yebisu_parity::demo::{DemoHerd, Line};

/// Every test can use `?`.
pub type Outcome = Result<(), Box<dyn std::error::Error>>;

/// Return, as every terminal sends it.
pub const ENTER: &[u8] = b"\r";
/// The Esc key.
pub const ESC: &[u8] = b"\x1b";

/// `text` as one bracketed paste, the way compose sends it.
pub fn paste(text: &str) -> Vec<u8> {
    [b"\x1b[200~", text.as_bytes(), b"\x1b[201~"].concat()
}

/// The words of `lines`, one string for each line.
pub fn words(lines: &[Line]) -> Vec<String> {
    lines
        .iter()
        .map(|line| line.iter().map(|span| span.text.as_str()).collect())
        .collect()
}

/// Everything the terminal at `address` shows, as text.
pub fn shown(herd: &DemoHerd, address: &str) -> Result<String, yebisu_parity::Error> {
    Ok(words(&herd.screen(address)?.lines).join("\n"))
}
