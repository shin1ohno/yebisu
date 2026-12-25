//! Cuts one terminal's output at the sequences this app reads itself,
//! however the output was split into reads: Kitty graphics commands
//! (`ESC _ G ... ESC \`), synchronized updates (`CSI ? 2026 h` / `l`), and,
//! only noted, resets (`ESC c`) and origin mode (`CSI ? 6 h` / `l`).
//!
//! Everything else passes in order and unchanged. A sequence or a character
//! whose end has not arrived is held back, at most `MAX_HELD` bytes; the body of a command
//! is handed on as it arrives and never kept here.

const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;
/// The longest start of a sequence held back: a private mode with many
/// parameters. A longer one is not one of ours.
pub(super) const MAX_HELD: usize = 40;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Event<'a> {
    /// Output for the emulator.
    Text(&'a [u8]),
    /// A graphics command begins; its body follows as `Body`.
    Begin,
    Body(&'a [u8]),
    End,
    /// The command was cut off by another sequence or a cancel.
    Abort,
    /// A synchronized update begins or ends.
    Sync(bool),
    /// Origin mode was set or reset, in the text just passed on.
    Origin(bool),
    /// The terminal was reset, in the text just passed on.
    Reset,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Command,
    /// ESC inside a command: `\` ends it.
    CommandEscape,
}

/// What a sequence starting with ESC is, as far as it has arrived.
enum Kind {
    /// More bytes decide.
    Open,
    Other,
    Graphics,
    Sync(bool),
    Origin(bool),
    Reset,
}

#[derive(Debug, Default)]
pub(super) struct Scanner {
    state: State,
    held: Vec<u8>,
}

/// How many bytes at the end of `bytes` begin a character that is not whole.
fn cut_character(bytes: &[u8]) -> usize {
    let tail = &bytes[bytes.len().saturating_sub(3)..];
    let lead = tail.iter().rposition(|byte| *byte >= 0xc0);
    lead.map(|at| &tail[at..])
        .filter(|cut| std::str::from_utf8(cut).is_err_and(|error| error.error_len().is_none()))
        .map_or(0, <[u8]>::len)
}

/// Reads the sequence at the start of `bytes`: its kind and length.
fn read(bytes: &[u8]) -> (Kind, usize) {
    match bytes {
        [first, ..] if *first != ESC => {
            let open = cut_character(bytes) == bytes.len();
            (if open { Kind::Open } else { Kind::Other }, 0)
        }
        [_] | [_, b'_'] | [_, b'['] => (Kind::Open, 0),
        [_, b'c', ..] => (Kind::Reset, 2),
        [_, b'_', b'G', ..] => (Kind::Graphics, 3),
        [_, b'[', b'?', rest @ ..] => {
            let Some(end) = rest
                .iter()
                .position(|byte| !matches!(byte, b'0'..=b'9' | b';'))
            else {
                let open = bytes.len() < MAX_HELD;
                return (if open { Kind::Open } else { Kind::Other }, 0);
            };
            let on = rest[end] == b'h';
            if !on && rest[end] != b'l' {
                return (Kind::Other, 0);
            }
            let modes = &rest[..end];
            if modes == b"2026" {
                (Kind::Sync(on), end + 4)
            } else if modes.split(|byte| *byte == b';').any(|mode| mode == b"6") {
                (Kind::Origin(on), end + 4)
            } else {
                (Kind::Other, 0)
            }
        }
        _ => (Kind::Other, 0),
    }
}

/// Where a synchronized update begins in `bytes` that does not end in them.
pub(super) fn open_update(bytes: &[u8]) -> Option<usize> {
    let at = memchr::memmem::rfind(bytes, b"\x1b[?2026h")?;
    let ends = memchr::memmem::find(&bytes[at..], b"\x1b[?2026l").is_some();
    (at > 0 && !ends).then_some(at)
}

impl Scanner {
    pub(super) fn feed(&mut self, mut bytes: &[u8], mut out: impl FnMut(Event<'_>)) {
        loop {
            match self.state {
                State::Ground if !self.held.is_empty() => {
                    let Some((&byte, rest)) = bytes.split_first() else {
                        return;
                    };
                    self.held.push(byte);
                    let (kind, _) = read(&self.held);
                    if matches!(kind, Kind::Open) {
                        bytes = rest;
                        continue;
                    }
                    // An ESC begins the next sequence: it is read again.
                    if matches!(kind, Kind::Other) && byte == ESC {
                        self.held.pop();
                    } else {
                        bytes = rest;
                    }
                    let held = std::mem::take(&mut self.held);
                    self.pass(&kind, &held, &mut out);
                }
                State::Ground => {
                    if bytes.is_empty() {
                        return;
                    }
                    bytes = self.ground(bytes, &mut out);
                }
                State::Command => {
                    let Some(at) = memchr::memchr3(ESC, CAN, SUB, bytes) else {
                        if !bytes.is_empty() {
                            out(Event::Body(bytes));
                        }
                        return;
                    };
                    if at > 0 {
                        out(Event::Body(&bytes[..at]));
                    }
                    if bytes[at] == ESC {
                        self.state = State::CommandEscape;
                    } else {
                        self.state = State::Ground;
                        out(Event::Abort);
                    }
                    bytes = &bytes[at + 1..];
                }
                State::CommandEscape => {
                    let Some((&byte, rest)) = bytes.split_first() else {
                        return;
                    };
                    self.state = State::Ground;
                    if byte == b'\\' {
                        bytes = rest;
                        out(Event::End);
                    } else {
                        self.held.push(ESC);
                        out(Event::Abort);
                    }
                }
            }
        }
    }

    /// Passes text up to the next sequence of ours; what follows it.
    fn ground<'a>(&mut self, bytes: &'a [u8], out: &mut impl FnMut(Event<'_>)) -> &'a [u8] {
        let mut from = 0;
        while let Some(at) = memchr::memchr(ESC, &bytes[from..]).map(|at| from + at) {
            let (kind, length) = read(&bytes[at..]);
            if matches!(kind, Kind::Other) {
                from = at + 1;
                continue;
            }
            if at > 0 {
                out(Event::Text(&bytes[..at]));
            }
            if matches!(kind, Kind::Open) {
                self.held.extend_from_slice(&bytes[at..]);
                return &[];
            }
            self.pass(&kind, &bytes[at..at + length], out);
            return &bytes[at + length..];
        }
        // The parser behind this can lose the letter after a character that
        // came in two reads.
        let (text, cut) = bytes.split_at(bytes.len() - cut_character(bytes));
        if !text.is_empty() {
            out(Event::Text(text));
        }
        self.held.extend_from_slice(cut);
        &[]
    }

    fn pass(&mut self, kind: &Kind, sequence: &[u8], out: &mut impl FnMut(Event<'_>)) {
        match kind {
            Kind::Graphics => {
                self.state = State::Command;
                out(Event::Begin);
            }
            Kind::Sync(on) => out(Event::Sync(*on)),
            Kind::Origin(on) => {
                out(Event::Text(sequence));
                out(Event::Origin(*on));
            }
            Kind::Reset => {
                out(Event::Text(sequence));
                out(Event::Reset);
            }
            Kind::Open | Kind::Other => out(Event::Text(sequence)),
        }
    }

    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        self.held.len()
    }
}

#[cfg(test)]
#[path = "scanner_tests.rs"]
mod tests;
