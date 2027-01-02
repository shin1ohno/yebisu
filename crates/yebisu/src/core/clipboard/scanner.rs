//! Finds OSC 52 writes in one terminal's output, however it is cut into
//! pieces: `ESC ] 52 ; <selection> ; <base64>` ended by BEL or `ESC \`.
//!
//! Outside an OSC 52 only ESC matters, so other output is skipped with
//! `memchr`. An ESC inside any string ends it, so a write wrapped for tmux
//! is found too.
use crate::osc52;

const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;
const CODE: &[u8] = b"52;";
/// The most base64 `osc52::decode` accepts.
pub(super) const MAX_ENCODED: usize = osc52::MAX_TEXT_BYTES.div_ceil(3) * 4 + 4;
/// More selection letters than there are selections is not a selection.
const MAX_SELECTION: u8 = 12;

#[derive(Clone, Copy, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    /// After `ESC ]`, with this much of `CODE` seen.
    Code(usize),
    /// The selection letters: how many, and whether `c` was one.
    Selection(u8, bool),
    /// The payload is in `Scanner::payload`.
    Payload,
    /// ESC in the payload: `\` ends the write, anything else abandons it.
    PayloadEscape,
}

#[derive(Default)]
pub(super) struct Scanner {
    state: State,
    payload: Vec<u8>,
    asked: bool,
}

impl Scanner {
    /// Reads the next output, and passes on each text it writes to the
    /// clipboard.
    pub(super) fn feed(&mut self, mut bytes: &[u8], mut copy: impl FnMut(String)) {
        loop {
            // The two states that run over many bytes skip or take them whole.
            match self.state {
                State::Ground => {
                    let Some(at) = memchr::memchr(ESC, bytes) else {
                        return;
                    };
                    bytes = &bytes[at + 1..];
                    self.state = State::Escape;
                }
                State::Payload => {
                    let text = bytes
                        .iter()
                        .position(|byte| *byte < b' ')
                        .unwrap_or(bytes.len());
                    if self.payload.len() + text > MAX_ENCODED {
                        self.abandon(State::Ground);
                        continue;
                    }
                    self.payload.extend_from_slice(&bytes[..text]);
                    bytes = &bytes[text..];
                }
                _ => {}
            }
            let Some((&byte, rest)) = bytes.split_first() else {
                return;
            };
            bytes = rest;
            self.step(byte, &mut copy);
        }
    }

    fn step(&mut self, byte: u8, copy: &mut impl FnMut(String)) {
        self.state = match (self.state, byte) {
            (State::Payload, BEL) | (State::PayloadEscape, b'\\') => {
                self.finish(copy);
                State::Ground
            }
            (State::Payload, ESC) => State::PayloadEscape,
            (State::Payload, CAN | SUB) => return self.abandon(State::Ground),
            // Terminals ignore other controls here, such as line breaks.
            (State::Payload, _) => State::Payload,
            (State::PayloadEscape, _) => {
                self.abandon(State::Escape);
                return self.step(byte, copy);
            }
            (_, ESC) => State::Escape,
            (State::Escape, b']') => State::Code(0),
            (State::Code(seen), byte) if CODE.get(seen) == Some(&byte) => {
                if seen + 1 == CODE.len() {
                    State::Selection(0, false)
                } else {
                    State::Code(seen + 1)
                }
            }
            // The iPad has one clipboard. As on Herdr 1, a write to only the
            // primary (`p`) or select (`s`) buffer, or a cut buffer, is not
            // a copy; no letter means the clipboard.
            (State::Selection(count, clipboard), b';') if count == 0 || clipboard => State::Payload,
            (State::Selection(count, clipboard), b'c' | b'p' | b'q' | b's' | b'0'..=b'7')
                if count < MAX_SELECTION =>
            {
                State::Selection(count + 1, clipboard || byte == b'c')
            }
            _ => State::Ground,
        };
    }

    fn abandon(&mut self, state: State) {
        self.payload = Vec::new();
        self.state = state;
    }

    /// Whether the program asked for the clipboard (`?`) since the last call.
    pub(super) fn take_asked(&mut self) -> bool {
        std::mem::take(&mut self.asked)
    }

    /// A `?` read is only noted; other text that is not base64 is dropped.
    fn finish(&mut self, copy: &mut impl FnMut(String)) {
        let payload = std::mem::take(&mut self.payload);
        self.asked |= payload == b"?";
        if let Some(text) = std::str::from_utf8(&payload).ok().and_then(osc52::decode)
            && !text.is_empty()
        {
            copy(text);
        }
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        self.payload.capacity()
    }
}

#[cfg(test)]
#[path = "scanner_tests.rs"]
mod tests;
