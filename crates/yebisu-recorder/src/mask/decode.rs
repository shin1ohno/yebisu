//! Other readings of a text. A shell reports a command line percent-encoded, a
//! notification carries base64, a dump shows bytes as digits, and Japanese has
//! letters of two widths. Each reading knows where its bytes came from, so a
//! value found in it is covered where it stands.

use super::{page::Page, shape};
use std::ops::Range;

/// Characters of base64 or digits that are worth a try; as many have to be
/// readable before the rest is looked at. A multiple of four.
const MIN_RUN: usize = 16;

/// A text made out of another one.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Reading {
    pub text: String,
    /// For each byte of the text the bytes it was made of.
    from: Vec<Range<usize>>,
    /// The same again, for a dump that shows each byte twice.
    also: Vec<Range<usize>>,
}

impl Reading {
    /// `bytes` as a text of the same length.
    fn new(bytes: Vec<u8>, from: Vec<Range<usize>>) -> Self {
        Self {
            text: text_of(bytes),
            from,
            also: Vec::new(),
        }
    }

    /// Where `range` of the text came from, `shift` bytes further on.
    pub fn places(&self, range: &Range<usize>, shift: usize) -> Vec<Range<usize>> {
        let mut places: Vec<Range<usize>> = Vec::new();
        for from in [&self.from, &self.also] {
            for part in from.get(range.clone()).unwrap_or_default() {
                let part = part.start + shift..part.end + shift;
                match places.last_mut() {
                    Some(last) if last.start <= part.start && part.start <= last.end => {
                        last.end = last.end.max(part.end);
                    }
                    _ if part.is_empty() => {}
                    _ => places.push(part),
                }
            }
        }
        places
    }
}

/// `bytes` as text; if they are none, everything but ASCII is a `?`.
pub(super) fn text_of(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|error| {
        let bytes = error.into_bytes();
        let ascii = bytes
            .iter()
            .map(|byte| if byte.is_ascii() { *byte } else { b'?' });
        ascii.map(char::from).collect()
    })
}

/// What a byte can mean for another reading.
const LETTER: u8 = 1;
const ESCAPE: u8 = 2;
/// The first byte of letters that have two widths, and the last one of the two
/// marks on kana.
const WIDTH: u8 = 4;
const MARK: u8 = 8;

const CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut at = 0;
    while at < 256 {
        let byte = at as u8;
        classes[at] = match byte {
            b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'+' | b'/' | b'_' | b'-' => LETTER,
            b'%' | b'\\' => ESCAPE,
            0xef => WIDTH,
            0x99 | 0x9a => MARK,
            _ => 0,
        };
        at += 1;
    }
    classes
};

fn is_readable(byte: u8) -> bool {
    matches!(byte, b' '..=b'~' | b'\n' | b'\r' | b'\t')
}

/// Whether `line` has a long run of letters, or any other sign of another
/// reading.
fn may_differ(line: &str) -> bool {
    let (mut length, mut longest, mut classes) = (0, 0, 0);
    for byte in line.bytes() {
        let class = CLASSES[usize::from(byte)];
        length = if class == LETTER { length + 1 } else { 0 };
        longest = longest.max(length);
        classes |= class;
    }
    longest >= MIN_RUN || classes & (ESCAPE | WIDTH | MARK) != 0
}

/// Calls `found` with every other reading of `line` that says something. Most
/// lines have none, and one look at each byte tells.
pub(super) fn each(line: &str, mut found: impl FnMut(Reading)) {
    if !may_differ(line) {
        return;
    }
    let (mut length, mut classes) = (0, 0);
    for (at, byte) in line.bytes().chain(*b" ").enumerate() {
        let class = CLASSES[usize::from(byte)];
        if class == LETTER {
            length += 1;
            continue;
        }
        if length >= MIN_RUN {
            let run = at - length..at;
            if let Some(reading) = base64(line, run.clone()) {
                found(reading);
            }
            digits(line, run, &mut found);
        }
        length = 0;
        // Kana are written with the same byte in other places.
        classes |= if class == MARK && line.as_bytes()[..at].ends_with(b"\xe3\x82") {
            WIDTH
        } else {
            class
        };
    }
    if classes & ESCAPE != 0
        && let Some(reading) = unescaped(line)
    {
        found(reading);
    }
    if classes & WIDTH != 0
        && let Some(reading) = of_one_width(line)
    {
        found(reading);
    }
}

/// `%5F`, `\u005f` and `\x5f` as the bytes they mean.
fn unescaped(line: &str) -> Option<Reading> {
    let bytes = line.as_bytes();
    let hex = |at: usize, length: usize| {
        let digits = line.get(at..at + length)?;
        let all = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        u8::from_str_radix(digits, 16).ok().filter(|_| all)
    };
    let escape = |at: usize| match (bytes[at], bytes.get(at + 1)) {
        (b'%', _) => Some((hex(at + 1, 2)?, 3)),
        (b'\\', Some(b'x')) => Some((hex(at + 2, 2)?, 4)),
        (b'\\', Some(b'u')) if line.get(at + 2..at + 4) == Some("00") => Some((hex(at + 4, 2)?, 6)),
        _ => None,
    };
    let signs = bytes.iter().enumerate();
    let mut signs = signs.filter(|(_, byte)| matches!(byte, b'%' | b'\\'));
    let (first, _) = signs.find(|(at, _)| escape(*at).is_some())?;
    let mut out = Vec::with_capacity(bytes.len());
    let mut from = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..first]);
    from.extend((0..first).map(|at| at..at + 1));
    let mut at = first;
    while at < bytes.len() {
        let (byte, length) = escape(at).unwrap_or((bytes[at], 1));
        // A line end inside a command would hide a value from its label.
        out.push(if byte.is_ascii_control() { b' ' } else { byte });
        from.push(at..at + length);
        at += length;
    }
    Some(Reading::new(out, from))
}

/// Letters of the other width: `ｈｕｎｔｅｒ２`, `ﾊﾟｽﾜｰﾄﾞ`, and `パ` as a letter
/// with a mark.
fn of_one_width(line: &str) -> Option<Reading> {
    if line.is_ascii() {
        return None;
    }
    let changes = |c: char| matches!(c, '\u{ff01}'..='\u{ff9f}' | '\u{3099}' | '\u{309a}');
    let first = line.find(changes)?;
    let mut reading = Reading::default();
    for (at, character) in line.char_indices() {
        let source = at..at + character.len_utf8();
        let mark = match character {
            '\u{3099}' | '\u{ff9e}' => Some(1),
            '\u{309a}' | '\u{ff9f}' => Some(2),
            _ => None,
        };
        let plain = match character {
            _ if at < first => character,
            '\u{ff01}'..='\u{ff5e}' => ascii_of(character),
            '\u{ff61}'..='\u{ff9d}' => katakana_of(character),
            _ => character,
        };
        if let Some(mark) = mark
            && let Some(last) = reading.text.pop()
        {
            // The marked letter comes one or two places after the plain one.
            let marked = char::from_u32(u32::from(last) + mark).unwrap_or(last);
            let whole = reading.from.len() - last.len_utf8();
            let start = reading.from[whole].start;
            reading.from.truncate(whole);
            reading.push(marked, start..source.end);
        } else {
            reading.push(plain, source);
        }
    }
    Some(reading)
}

impl Reading {
    fn push(&mut self, character: char, from: Range<usize>) {
        self.text.push(character);
        self.from
            .extend(std::iter::repeat_n(from, character.len_utf8()));
    }
}

fn ascii_of(character: char) -> char {
    char::from_u32(u32::from(character) - 0xfee0).unwrap_or(character)
}

fn katakana_of(character: char) -> char {
    const WIDE: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";
    let at = u32::from(character) - 0xff61;
    WIDE.chars().nth(at as usize).unwrap_or(character)
}

/// A run of base64 whose content a person can read.
fn base64(line: &str, run: Range<usize>) -> Option<Reading> {
    let text = &line[run.clone()];
    let start = shape::from_base64(&text[..MIN_RUN])?;
    if !start.iter().all(|byte| is_readable(*byte)) {
        return None; // nearly every long word ends here
    }
    let text = shape::decoded(text)?;
    let from = (0..text.len())
        .map(|at| run.start + at * 4 / 3..run.start + (at * 8 + 7) / 6 + 1)
        .collect();
    let bytes = text
        .bytes()
        .map(|byte| if byte < b' ' { b' ' } else { byte });
    Some(Reading::new(bytes.collect(), from))
}

/// Digits that are the codes of readable characters. Letters of base64 can
/// stand before them, as in `+q6768`.
fn digits(line: &str, run: Range<usize>, found: &mut impl FnMut(Reading)) {
    let bytes = line.as_bytes();
    let mut at = run.start;
    while at < run.end {
        let length = bytes[at..run.end]
            .iter()
            .take_while(|byte| byte.is_ascii_hexdigit())
            .count();
        if length >= MIN_RUN && length.is_multiple_of(2) {
            let codes: Option<Vec<u8>> = (at..at + length)
                .step_by(2)
                .map(|at| u8::from_str_radix(&line[at..at + 2], 16).ok())
                .map(|code| code.filter(|code| is_readable(*code)))
                .collect();
            if let Some(codes) = codes {
                let from = (at..at + length).step_by(2).map(|at| at..at + 2);
                found(Reading::new(codes, from.collect()));
            }
        }
        at += length + 1;
    }
}

/// The bytes that dumps on `page` show, rows that follow each other as one
/// text. The places are those of the page.
pub(super) fn dumps(page: &Page) -> Vec<Reading> {
    let mut dumps = Vec::new();
    let mut open: Option<(Vec<u8>, Reading)> = None;
    for row in &page.rows {
        match dumped(&page.text[row.range()], row.start) {
            Some(Dumped {
                bytes,
                digits,
                shown,
            }) => {
                let (all, reading) = open.get_or_insert_default();
                all.extend(bytes);
                reading.from.extend(digits);
                reading.also.extend(shown);
            }
            None => dumps.extend(open.take()),
        }
    }
    dumps.extend(open);
    dumps
        .into_iter()
        .map(|(bytes, reading)| {
            let bytes = bytes.iter().map(|byte| match byte {
                b' '..=b'~' => *byte,
                _ => b' ',
            });
            Reading {
                text: text_of(bytes.collect()),
                ..reading
            }
        })
        .collect()
}

/// Whether a row looks like one of a dump.
pub(super) fn is_dumped(page: &Page, row: usize) -> bool {
    let row = page.rows.get(row);
    row.is_some_and(|row| dumped(&page.text[row.range()], row.start).is_some())
}

struct Dumped {
    bytes: Vec<u8>,
    /// Where the digits of each byte are, and where it stands as a character.
    digits: Vec<Range<usize>>,
    shown: Vec<Range<usize>>,
}

/// One row of `xxd`, `hexdump -C` or `od`: an address, codes, and characters.
fn dumped(row: &str, shift: usize) -> Option<Dumped> {
    let bytes = row.as_bytes();
    let word = |from: usize| {
        let start = from
            + bytes[from..]
                .iter()
                .take_while(|byte| **byte == b' ')
                .count();
        // Longer than any address or code: a checksum.
        let rest = &bytes[start..bytes.len().min(start + 20)];
        let length = rest
            .iter()
            .take_while(|byte| byte.is_ascii_hexdigit())
            .count();
        (length > 0).then_some(start..start + length)
    };
    let address = word(0).filter(|address| (6..=16).contains(&address.len()))?;
    let mut at = address.end + usize::from(bytes.get(address.end) == Some(&b':'));
    let mut dumped = Dumped {
        bytes: Vec::new(),
        digits: Vec::new(),
        shown: Vec::new(),
    };
    while bytes.get(at) == Some(&b' ')
        && let Some(codes) = word(at)
        && codes.len().is_multiple_of(2)
        && codes.len() <= 16
    {
        for code in codes.clone().step_by(2) {
            dumped
                .bytes
                .push(u8::from_str_radix(&row[code..code + 2], 16).ok()?);
            dumped.digits.push(shift + code..shift + code + 2);
        }
        at = codes.end;
        if let Some(start) = characters(&bytes[at..], &dumped.bytes) {
            let start = shift + at + start;
            dumped.shown = (0..dumped.bytes.len())
                .map(|index| start + index..start + index + 1)
                .collect();
            return Some(dumped);
        }
    }
    let ends = bytes[at..].iter().all(|byte| *byte == b' ');
    dumped.shown = vec![0..0; dumped.bytes.len()];
    (ends && dumped.bytes.len() >= 4).then_some(dumped)
}

/// Where `rest` of a row shows `codes` as characters, if it does.
fn characters(rest: &[u8], codes: &[u8]) -> Option<usize> {
    let blanks = rest.iter().take_while(|byte| **byte == b' ').count();
    let frame = usize::from(matches!(rest.get(blanks), Some(b'|' | b'>')));
    let start = blanks + frame;
    let shown = rest.get(start..start + codes.len())?;
    let same = shown.iter().zip(codes).all(|(shown, code)| match code {
        b' '..=b'~' => shown == code,
        _ => !shown.is_ascii_alphanumeric(),
    });
    let ends = rest[start + codes.len()..]
        .iter()
        .all(|byte| matches!(byte, b' ' | b'|' | b'<'));
    (blanks + frame >= 2 && same && ends).then_some(start)
}

#[cfg(test)]
#[path = "decode_tests.rs"]
mod tests;
