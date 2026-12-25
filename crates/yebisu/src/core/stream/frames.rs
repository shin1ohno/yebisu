//! Follows the frames in one direction of a Herdr 2 connection without
//! keeping their payloads: one line of JSON, then
//! `[channel u32 LE][kind u8][len u32 LE][payload]`.
use sheprd_core_client::frame::{HEADER, Kind};

/// Where the direction is; bytes may be split anywhere.
#[derive(Default)]
pub(super) struct Frames {
    /// The JSON line (hello or its answer) has passed.
    framed: bool,
    header: [u8; HEADER],
    /// Bytes of `header` seen.
    filled: usize,
    /// Payload bytes still to come.
    left: usize,
}

/// The frames that ended in the bytes just passed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Passed {
    /// JSON-RPC messages on channel 0: calls going out, answers coming in.
    pub(super) calls: u64,
    /// Frames of any stream channel.
    pub(super) streams: u64,
}

impl Frames {
    pub(super) fn pass(&mut self, mut bytes: &[u8]) -> Passed {
        let mut passed = Passed::default();
        if !self.framed {
            let Some(end) = bytes.iter().position(|byte| *byte == b'\n') else {
                return passed;
            };
            self.framed = true;
            bytes = bytes.get(end + 1..).unwrap_or_default();
        }
        while !bytes.is_empty() {
            if self.filled < HEADER {
                let take = (HEADER - self.filled).min(bytes.len());
                let (now, rest) = bytes.split_at(take);
                for (slot, byte) in self.header.iter_mut().skip(self.filled).zip(now) {
                    *slot = *byte;
                }
                self.filled += take;
                bytes = rest;
                if self.filled < HEADER {
                    break;
                }
                let [_, _, _, _, _, length @ ..] = self.header;
                // A length the client refuses ends the connection there.
                self.left = usize::try_from(u32::from_le_bytes(length)).unwrap_or(usize::MAX);
            }
            let take = self.left.min(bytes.len());
            self.left -= take;
            bytes = bytes.get(take..).unwrap_or_default();
            if self.left == 0 {
                self.filled = 0;
                let [a, b, c, d, kind, ..] = self.header;
                match u32::from_le_bytes([a, b, c, d]) {
                    0 if kind == u8::from(Kind::Data) => passed.calls += 1,
                    0 => {}
                    _ => passed.streams += 1,
                }
            }
        }
        passed
    }
}
