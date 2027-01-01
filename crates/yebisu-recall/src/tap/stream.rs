//! Bytes on their way into the emulator: the parser, and what it cannot say.
//!
//! `vte`'s parser hides whether it is inside a sequence, buffers operating
//! system commands without a limit, and loses a character when a piece of
//! output ends inside one. [`Stream`] follows the same state machine next to
//! it and hands it only whole characters and bounded sequences. It also knows
//! where each printed character began, and holds synchronized updates back.

use super::{Observer, Tap};
use alacritty_terminal::vte::ansi::{Handler, Processor, Timeout};
use std::time::Duration;

/// Bytes of one unfinished sequence that the parser is given.
const MAX_SEQUENCE: usize = 8 << 10;
/// Bytes of one held update, as in `vte`; a longer one shows as it arrives.
const MAX_HELD: usize = 2 << 20;

/// Bytes of the numbers of a sequence that is taken in one go.
const MAX_SIMPLE: usize = 64;

const ESC: u8 = 0x1b;
const BEGIN_UPDATE: &[u8] = b"\x1b[?2026h";
pub(crate) const END_UPDATE: &[u8] = b"\x1b[?2026l";
/// Ends a sequence without any effect.
const CANCEL: &[u8] = b"\x18";

/// Updates are held here, not in `vte`, so the parser never waits.
#[derive(Default)]
struct Immediately;

impl Timeout for Immediately {
    fn set_timeout(&mut self, _: Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

/// The states of `vte` 0.15's parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    CsiEntry,
    CsiParam,
    CsiIntermediate,
    CsiIgnore,
    Osc,
    DcsEntry,
    DcsParam,
    DcsIntermediate,
    /// A device control string's data, which nothing here reads.
    DcsData,
    /// Any other string, which nothing here reads either.
    Ignored,
}

impl State {
    fn next(self, byte: u8) -> Self {
        use State::*;
        match (self, byte) {
            (Ground, _) => Ground,
            (_, 0x18 | 0x1a) => Ground,
            (_, ESC) => Escape,
            (Escape, 0x20..=0x2f) => EscapeIntermediate,
            (Escape, b'P') => DcsEntry,
            (Escape, b'X' | b'^' | b'_') => Ignored,
            (Escape, b'[') => CsiEntry,
            (Escape, b']') => Osc,
            (Escape | EscapeIntermediate, 0x30..=0x7e) => Ground,
            (CsiEntry | CsiParam | CsiIntermediate | CsiIgnore, 0x40..=0x7e) => Ground,
            (CsiEntry | CsiParam | CsiIntermediate, 0x20..=0x2f) => CsiIntermediate,
            (CsiEntry, 0x30..=0x3f) | (CsiParam, 0x30..=0x3b) => CsiParam,
            (CsiParam, 0x3c..=0x3f) | (CsiIntermediate, 0x30..=0x3f) => CsiIgnore,
            (Osc, 0x07) => Ground,
            (DcsEntry | DcsParam | DcsIntermediate, 0x40..=0x7e) => DcsData,
            (DcsEntry | DcsParam | DcsIntermediate, 0x20..=0x2f) => DcsIntermediate,
            (DcsEntry, 0x30..=0x3f) | (DcsParam, 0x30..=0x3b) => DcsParam,
            (DcsParam, 0x3c..=0x3f) | (DcsIntermediate, 0x30..=0x3f) => Ignored,
            (DcsData, 0x9c) => Ground,
            (state, _) => state,
        }
    }

    /// Whether the parser keeps `byte` for the end of the sequence. Controls
    /// inside a sequence act at once and are not part of it.
    fn keeps(self, byte: u8) -> bool {
        match self {
            Self::Ground | Self::DcsData | Self::Ignored => false,
            Self::Osc => byte >= 0x20,
            _ => (0x20..0x7f).contains(&byte),
        }
    }
}

/// An update between its begin and its end.
#[derive(Default)]
struct Held {
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Stream {
    parser: Processor<Immediately>,
    state: State,
    /// The unfinished sequence, or the first bytes of an unfinished character.
    pending: Vec<u8>,
    holds: bool,
    held: Option<Held>,
    syncs: u64,
}

impl Stream {
    pub(super) fn hold_updates(&mut self) {
        self.holds = true;
    }

    pub(super) fn holding(&self) -> bool {
        self.held.is_some()
    }

    pub(super) fn syncs(&self) -> u64 {
        self.syncs
    }

    pub(super) fn restart(&mut self) {
        *self = Self {
            holds: self.holds,
            syncs: self.syncs,
            ..Self::default()
        };
    }

    pub(super) fn unfinished(&self) -> Vec<u8> {
        match &self.held {
            // An update begins at the end of a sequence: nothing is pending.
            Some(held) => [BEGIN_UPDATE, &held.bytes].concat(),
            None => self.pending.clone(),
        }
    }

    /// Bytes of a character that has not arrived whole: received and not
    /// applied. A sequence is applied byte by byte.
    #[cfg(test)]
    pub(super) fn partial(&self) -> u64 {
        match self.state {
            State::Ground => self.pending.len() as u64,
            _ => 0,
        }
    }

    pub(super) fn feed<O: Observer>(&mut self, tap: &mut Tap<O>, bytes: &[u8]) {
        let mut rest = bytes;
        while !rest.is_empty() {
            rest = if self.held.is_some() {
                self.hold(tap, rest)
            } else {
                self.apply(tap, rest)
            };
        }
    }

    /// Applies what is held; the program did not end it, or not in time.
    pub(super) fn release<O: Observer>(&mut self, tap: &mut Tap<O>) {
        let Some(held) = self.held.take() else { return };
        // An update inside an update is the same one.
        let holds = std::mem::take(&mut self.holds);
        let mut rest = &held.bytes[..];
        while !rest.is_empty() {
            rest = self.apply(tap, rest);
        }
        self.holds = holds;
    }

    /// Adds to the held update up to its end, and returns the rest.
    fn hold<'a, O: Observer>(&mut self, tap: &mut Tap<O>, bytes: &'a [u8]) -> &'a [u8] {
        let Some(held) = &mut self.held else {
            return bytes;
        };
        let known = held.bytes.len();
        let room = MAX_HELD.saturating_sub(known);
        let (now, later) = bytes.split_at(bytes.len().min(room));
        held.bytes.extend_from_slice(now);
        // The end may have begun in an earlier piece.
        let from = known.saturating_sub(END_UPDATE.len() - 1);
        let end = held.bytes[from..]
            .windows(END_UPDATE.len())
            .position(|window| window == END_UPDATE)
            .map(|at| from + at + END_UPDATE.len());
        match end {
            Some(end) => {
                held.bytes.truncate(end);
                self.release(tap);
                &bytes[end - known..]
            }
            None => {
                if held.bytes.len() >= MAX_HELD {
                    self.release(tap);
                }
                later
            }
        }
    }

    /// Applies one run of text or one sequence, and returns the rest.
    fn apply<'a, O: Observer>(&mut self, tap: &mut Tap<O>, bytes: &'a [u8]) -> &'a [u8] {
        if self.state != State::Ground {
            return self.sequence(tap, bytes);
        }
        if !self.pending.is_empty() {
            return self.finish_character(tap, bytes);
        }
        let end = bytes.iter().position(|byte| *byte == ESC);
        let (text, rest) = bytes.split_at(end.unwrap_or(bytes.len()));
        match end {
            Some(_) => {
                self.text(tap, text);
                self.sequence(tap, rest)
            }
            None => {
                let (whole, cut) = text.split_at(whole_characters(text));
                self.text(tap, whole);
                self.pending.extend_from_slice(cut);
                rest
            }
        }
    }

    /// Puts together a character that the last piece ended inside.
    fn finish_character<'a, O: Observer>(&mut self, tap: &mut Tap<O>, bytes: &'a [u8]) -> &'a [u8] {
        let Some((next, rest)) = bytes.split_first() else {
            return bytes;
        };
        self.pending.push(*next);
        match std::str::from_utf8(&self.pending) {
            Err(error) if error.error_len().is_none() => rest,
            Ok(_) => {
                let character = std::mem::take(&mut self.pending);
                self.text(tap, &character);
                rest
            }
            Err(_) => {
                // `next` begins something else; what came before it is broken.
                self.pending.pop();
                let broken = std::mem::take(&mut self.pending);
                self.text(tap, &broken);
                bytes
            }
        }
    }

    /// Text and controls outside any sequence, whole characters or broken
    /// ones: nothing that follows can complete it.
    fn text<O: Observer>(&mut self, tap: &mut Tap<O>, text: &[u8]) {
        for chunk in text.utf8_chunks() {
            self.valid(tap, chunk.valid());
            if !chunk.invalid().is_empty() {
                print(tap, '\u{fffd}', chunk.invalid().len());
            }
        }
    }

    fn valid<O: Observer>(&mut self, tap: &mut Tap<O>, text: &str) {
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let mut length = tap.print_plain(rest);
            if length == 0 {
                // One character in the parser's way, or a line end.
                length = first.len_utf8();
                match first {
                    '\r' => Handler::carriage_return(tap),
                    '\n' => Handler::linefeed(tap),
                    _ if first.is_control() => self.parser.advance(tap, &rest.as_bytes()[..length]),
                    _ => Handler::input(tap, first),
                }
                advance(tap, length);
            }
            rest = &rest[length..];
        }
    }

    /// The bytes of one sequence, up to its end or the end of the input.
    fn sequence<'a, O: Observer>(&mut self, tap: &mut Tap<O>, bytes: &'a [u8]) -> &'a [u8] {
        tap.in_sequence = true;
        let rest = self.inside(tap, bytes);
        tap.in_sequence = false;
        rest
    }

    fn inside<'a, O: Observer>(&mut self, tap: &mut Tap<O>, bytes: &'a [u8]) -> &'a [u8] {
        if self.state == State::Ground
            && let Some(length) = simple(bytes)
        {
            self.parser.advance(tap, &bytes[..length]);
            advance(tap, length);
            return &bytes[length..];
        }
        let mut from = 0;
        for (at, &byte) in bytes.iter().enumerate() {
            let was = self.state;
            self.state = if was == State::Ground {
                State::Escape
            } else {
                was.next(byte)
            };
            if self.state == State::Ground {
                let own = matches!(byte, b'a' | b'b' | b'e');
                if let Some(numbers) = own.then(|| numbers(&self.pending)).flatten() {
                    self.parser.advance(tap, &bytes[from..at]);
                    self.parser.advance(tap, CANCEL);
                    if let Some(count) = only_number(numbers) {
                        match byte {
                            // The parser would do it character by character.
                            b'b' => tap.repeat(count.max(1)),
                            // It makes other movements of these two.
                            b'a' => tap.shift(0, count),
                            _ => tap.shift(count, 0),
                        }
                    }
                } else {
                    self.parser.advance(tap, &bytes[from..=at]);
                }
                advance(tap, at + 1);
                self.pending.push(byte);
                let begins = self.holds && begins_update(&self.pending);
                match &self.pending[..] {
                    b"\x1b[!p" => tap.soft_reset(),
                    b"\x1b[22J" => tap.scroll_away(),
                    _ => {}
                }
                self.pending.clear();
                if begins {
                    self.syncs += 1;
                    self.held = Some(Held::default());
                }
                return &bytes[at + 1..];
            }
            if self.state == State::Escape && byte == ESC {
                self.pending.clear();
                self.pending.push(byte);
            } else if self.state.keeps(byte) || (was.keeps(byte) && self.state != was) {
                if self.pending.len() < MAX_SEQUENCE || self.state != was {
                    self.pending.push(byte);
                } else {
                    // Not given to the parser either: it would keep the byte,
                    // and what is pending must stay what the parser has.
                    self.parser.advance(tap, &bytes[from..at]);
                    from = at + 1;
                }
            }
        }
        self.parser.advance(tap, &bytes[from..]);
        advance(tap, bytes.len());
        &[]
    }
}

/// The length of the control sequence at the start of `bytes`, if it is whole and
/// one that only the parser has to see: a colour, a movement, an erasure.
fn simple(bytes: &[u8]) -> Option<usize> {
    let rest = bytes.strip_prefix(b"\x1b[")?;
    let is_number = |byte: &u8| matches!(byte, b'0'..=b'9' | b';' | b':');
    let end = rest.iter().take(MAX_SIMPLE).position(|b| !is_number(b))?;
    match rest[end] {
        b'A'..=b'D' | b'G' | b'H' | b'K' | b'X' | b'd' | b'f' | b'm' | b'r' => {}
        // `CSI 22 J` is not one of them.
        b'J' if end <= 1 => {}
        _ => return None,
    }
    Some(end + 3)
}

/// Prints one character that `bytes` bytes stand for, from the current offset.
fn print<O: Observer>(tap: &mut Tap<O>, character: char, bytes: usize) {
    Handler::input(tap, character);
    advance(tap, bytes);
}

fn advance<O: Observer>(tap: &mut Tap<O>, bytes: usize) {
    if let Some(origins) = &mut tap.origins {
        origins.applied += bytes as u64;
    }
}

/// How much of `text` ends at the end of a character; what follows is the
/// valid start of one that the next piece may complete.
fn whole_characters(text: &[u8]) -> usize {
    let tail = text.len().saturating_sub(3);
    for (at, byte) in text.iter().enumerate().skip(tail) {
        if *byte >= 0xc0 {
            let cut = std::str::from_utf8(&text[at..])
                .is_err_and(|error| error.valid_up_to() == 0 && error.error_len().is_none());
            if cut {
                return at;
            }
        }
    }
    text.len()
}

/// The numbers of a control sequence that has nothing else before its end.
fn numbers(sequence: &[u8]) -> Option<&[u8]> {
    let numbers = sequence.strip_prefix(b"\x1b[")?;
    let plain = |byte: &u8| matches!(byte, b'0'..=b'9' | b';' | b':');
    numbers.iter().all(plain).then_some(numbers)
}

/// 1 without a number. With several of them the core does nothing.
fn only_number(numbers: &[u8]) -> Option<usize> {
    if numbers.is_empty() {
        return Some(1);
    }
    let number = numbers.iter().try_fold(0_u16, |number, byte| {
        let digit = byte.is_ascii_digit().then(|| u16::from(byte - b'0'))?;
        Some(number.saturating_mul(10).saturating_add(digit))
    });
    number.map(usize::from)
}

/// Whether `sequence` is a private mode set that names mode 2026.
fn begins_update(sequence: &[u8]) -> bool {
    sequence
        .strip_prefix(b"\x1b[?")
        .and_then(|rest| rest.strip_suffix(b"h"))
        .is_some_and(|modes| {
            modes
                .split(|byte| *byte == b';')
                .any(|mode| mode == b"2026")
        })
}
