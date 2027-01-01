//! What the bytes a Herdr 2 terminal gets mean: herdr-core passes input
//! through unencoded, so the client already spelled every key as the program's
//! modes ask. This reads those spellings back (the legacy xterm keys and the
//! kitty keyboard protocol of `sheprd-terminal`'s `input`).
//!
//! One frame is one input of the app, so text that came together stays
//! together and text of two frames is never joined. Some keys have the same
//! byte in the legacy encoding; then the name is the terminal's usual one:
//! Ctrl-I is `tab`, Ctrl-M `enter`, Ctrl-[ `escape`, Ctrl-Backspace `ctrl-h`,
//! Ctrl-/ `ctrl-_`, Ctrl-2 `ctrl-space`.
//!
//! A key report of the kitty protocol has a name only where a program asked
//! for reports. Any other program would print its bytes, so there it is raw.
use super::chord::{ALT, CONTROL, HYPER, META, SHIFT, SUPER, character, chord, key, raw};
use yebisu_check::event::{KeyPhase, Received};

const ESC: u8 = 0x1b;
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";
/// kitty's code for F13; F14 to F35 follow it.
const F13: u32 = 57376;

/// Reads one terminal's input. Only a paste can span frames.
#[derive(Default)]
pub(super) struct Decoder {
    paste: Option<Vec<u8>>,
}

/// One input and the bytes that were it.
pub(super) type Input = (Received, Vec<u8>);

impl Decoder {
    /// Everything `bytes` holds, in order; what an open paste still lacks is
    /// kept for the next frame or `finish`. `reports`: the program reads key
    /// reports.
    pub(super) fn feed(&mut self, bytes: &[u8], reports: bool) -> Vec<Input> {
        let mut found = Vec::new();
        let mut rest = bytes;
        while !rest.is_empty() || self.paste.is_some() {
            if let Some(open) = &mut self.paste {
                // The end may lie across two frames.
                let from = open.len().saturating_sub(PASTE_END.len());
                open.extend_from_slice(rest);
                let Some(end) = position(&open[from..], PASTE_END).map(|at| from + at) else {
                    return found;
                };
                let after = open.len() - end - PASTE_END.len();
                rest = &bytes[bytes.len() - after..];
                let whole = [PASTE_START, &open[..end], PASTE_END].concat();
                found.push((pasted(&open[..end]), whole));
                self.paste = None;
            } else if let Some(after) = rest.strip_prefix(PASTE_START) {
                self.paste = Some(Vec::new());
                rest = after;
            } else {
                let (what, used) = next(rest, reports);
                found.push((what, rest[..used].to_vec()));
                rest = &rest[used..];
            }
        }
        found
    }

    /// A paste whose end never came, when the terminal or its link ends.
    pub(super) fn finish(&mut self) -> Option<Input> {
        let open = [PASTE_START, &self.paste.take()?].concat();
        Some((raw(&open), open))
    }
}

fn position(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|window| window == what)
}

fn pasted(bytes: &[u8]) -> Received {
    match std::str::from_utf8(bytes) {
        Ok(text) => Received::Paste(text.to_owned()),
        Err(_) => raw(bytes),
    }
}

/// The first input in `bytes` (never empty) and the bytes it took: at least
/// one, so nothing is skipped and the caller always moves on.
pub(super) fn next(bytes: &[u8], reports: bool) -> (Received, usize) {
    let valid = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let good = error.valid_up_to();
            if good == 0 {
                let used = error.error_len().unwrap_or(bytes.len());
                return (raw(&bytes[..used]), used);
            }
            std::str::from_utf8(&bytes[..good]).unwrap_or_default()
        }
    };
    let text = valid.split(|c: char| c.is_ascii_control()).next();
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        return (Received::Text(text.to_owned()), text.len());
    }
    if bytes[0] == ESC {
        return escape(bytes, reports);
    }
    (key(control(bytes[0], 0), KeyPhase::Down), 1)
}

/// The key of a control byte, or of DEL.
fn control(byte: u8, modifiers: u8) -> String {
    let ctrl = modifiers | CONTROL;
    match byte {
        0 => chord(ctrl, "space"),
        b'\t' => chord(modifiers, "tab"),
        b'\r' => chord(modifiers, "enter"),
        ESC => chord(modifiers, "escape"),
        0x7f => chord(modifiers, "backspace"),
        0x1c => chord(ctrl, "\\"),
        0x1d => chord(ctrl, "]"),
        0x1e => chord(ctrl, "^"),
        0x1f => chord(ctrl, "_"),
        byte => character(char::from(byte | 0x60), ctrl),
    }
}

/// Input that starts with ESC: a key sequence, or Alt with what follows.
fn escape(bytes: &[u8], reports: bool) -> (Received, usize) {
    match bytes.get(1) {
        None => (key(control(ESC, 0), KeyPhase::Down), 1),
        Some(b'[') if bytes.len() > 2 => sequence(bytes, reports),
        Some(b'O') if bytes.len() > 2 && letter(bytes[2]).is_some() => {
            let name = letter(bytes[2]).unwrap_or_default();
            (key(name.to_owned(), KeyPhase::Down), 3)
        }
        Some(byte) if byte.is_ascii_control() => (key(control(*byte, ALT), KeyPhase::Down), 2),
        Some(_) => {
            // Alt sends ESC before the character it types.
            let valid = bytes[1..].utf8_chunks().next().map(|chunk| chunk.valid());
            match valid.and_then(|text| text.chars().next()) {
                Some(c) => (key(character(c, ALT), KeyPhase::Down), 1 + c.len_utf8()),
                None => (key(control(ESC, 0), KeyPhase::Down), 1),
            }
        }
    }
}

/// A CSI sequence: a key, or the whole sequence as raw bytes.
fn sequence(bytes: &[u8], reports: bool) -> (Received, usize) {
    let body = &bytes[2..];
    let Some(end) = body.iter().position(|byte| !(0x20..=0x3f).contains(byte)) else {
        return (raw(bytes), bytes.len());
    };
    let used = end + 3;
    if !(0x40..=0x7e).contains(&body[end]) {
        // Not a sequence after all; what broke it is read on its own.
        return (raw(&bytes[..used - 1]), used - 1);
    }
    if body[end] == b'M' && end == 0 {
        // An X10 mouse report: three more characters.
        let used = bytes.len().min(used + 3);
        return (raw(&bytes[..used]), used);
    }
    let what = std::str::from_utf8(&body[..end])
        .ok()
        .and_then(|parameters| named(parameters, body[end], reports));
    (what.unwrap_or_else(|| raw(&bytes[..used])), used)
}

/// The key of a CSI sequence: `code;modifiers:event` and its final byte.
fn named(parameters: &str, last: u8, reports: bool) -> Option<Received> {
    let mut fields = parameters.split(';');
    let number = fields.next()?.split(':').next()?;
    let mut second = fields.next().unwrap_or_default().split(':');
    let modifiers = match second.next().unwrap_or_default() {
        "" => 0,
        value => modifiers(value.parse().ok()?)?,
    };
    let event = second.next();
    if !reports && (last == b'u' || event.is_some()) {
        return None;
    }
    let phase = match event.unwrap_or("1") {
        "1" => KeyPhase::Down,
        "2" => KeyPhase::Repeat,
        "3" => KeyPhase::Up,
        _ => return None,
    };
    let chord = match last {
        b'u' => unicode(number.parse().ok()?, modifiers)?,
        b'~' => chord(modifiers, tilde(number.parse().ok()?)?),
        b'Z' if matches!(number, "" | "1") => chord(modifiers | SHIFT, "tab"),
        last if matches!(number, "" | "1") => chord(modifiers, letter(last)?),
        _ => return None,
    };
    Some(key(chord, phase))
}

/// kitty's modifier parameter: 1 plus shift 1, alt 2, control 4, super 8,
/// hyper 16, meta 32; the lock keys above them are no part of a chord.
fn modifiers(parameter: u16) -> Option<u8> {
    let bits = parameter.checked_sub(1)?;
    Some(
        [SHIFT, ALT, CONTROL, SUPER, HYPER, META]
            .into_iter()
            .enumerate()
            .filter(|(index, _)| bits & (1 << index) != 0)
            .fold(0, |all, (_, bit)| all | bit),
    )
}

fn unicode(code: u32, modifiers: u8) -> Option<String> {
    Some(match code {
        0 => chord(modifiers | CONTROL, "space"),
        9 => chord(modifiers, "tab"),
        13 => chord(modifiers, "enter"),
        27 => chord(modifiers, "escape"),
        127 => chord(modifiers, "backspace"),
        F13..=57398 => chord(modifiers, &format!("f{}", code - F13 + 13)),
        // The rest of kitty's private range: keys no iPad keyboard sends.
        57344..=63743 => return None,
        code => character(char::from_u32(code).filter(|c| !c.is_control())?, modifiers),
    })
}

fn letter(last: u8) -> Option<&'static str> {
    Some(match last {
        b'A' => "up",
        b'B' => "down",
        b'C' => "right",
        b'D' => "left",
        b'F' => "end",
        b'H' => "home",
        b'P' => "f1",
        b'Q' => "f2",
        b'R' => "f3",
        b'S' => "f4",
        _ => return None,
    })
}

fn tilde(number: u8) -> Option<&'static str> {
    Some(match number {
        2 => "insert",
        3 => "delete",
        5 => "pageup",
        6 => "pagedown",
        15 => "f5",
        17 => "f6",
        18 => "f7",
        19 => "f8",
        20 => "f9",
        21 => "f10",
        23 => "f11",
        24 => "f12",
        25 => "f13",
        26 => "f14",
        28 => "f15",
        29 => "f16",
        31 => "f17",
        32 => "f18",
        33 => "f19",
        34 => "f20",
        _ => return None,
    })
}

#[cfg(test)]
#[path = "decode_tests.rs"]
mod tests;
