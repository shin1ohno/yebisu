//! `clear` empties the history. It writes erase history, home, erase screen
//! (`CSI 3J CSI H CSI 2J`), and the pinned emulator erases the screen by
//! moving it into the history, so up to a screen of old lines came back above
//! the empty one (herdr-app #417). Erasing the history last means the same and
//! leaves none, so the bytes from the host are put in that order.
//!
//! It works on the connection's stream, below its framing: the sequences keep
//! their length and only change places, and control characters appear in no
//! other part of the protocol, whose requests and answers are JSON. A sequence
//! cut by a read or a frame passes as it came. The fork's emulator is where
//! this belongs (`sheprd-terminal`); it goes once a pin does it there.
use std::io::{Read, Result, Write};

const HISTORY: &[u8] = b"\x1b[3J";
const HOME: &[u8] = b"\x1b[H";
const SCREEN: &[u8] = b"\x1b[2J";

/// Puts erase history after the erase screen that follows it at once.
fn reorder(mut bytes: &mut [u8]) {
    while let Some(at) = bytes.windows(HISTORY.len()).position(|w| w == HISTORY) {
        bytes = &mut bytes[at..];
        let next = &bytes[HISTORY.len()..];
        let home = next.strip_prefix(HOME);
        let moved = if home.unwrap_or(next).starts_with(SCREEN) {
            SCREEN.len() + home.map_or(0, |_| HOME.len())
        } else {
            0
        };
        bytes[..HISTORY.len() + moved].rotate_left(HISTORY.len());
        // Where erase history now is, or past one that stays.
        let from = if moved == 0 { HISTORY.len() } else { moved };
        bytes = &mut bytes[from..];
    }
}

/// A core connection's stream that delivers `clear` in the order above.
pub(super) struct ClearOrder<S>(pub(super) S);

impl<S: Read> Read for ClearOrder<S> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let count = self.0.read(buffer)?;
        reorder(&mut buffer[..count]);
        Ok(count)
    }
}

impl<S: Write> Write for ClearOrder<S> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.0.write(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
#[path = "clear_order_tests.rs"]
mod tests;
