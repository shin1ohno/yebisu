//! What a value looks like. A rule knows a secret by its label or its prefix;
//! these tests tell a random value from a word, a path or a piece of code, so
//! that only values nobody would write by hand are looked for elsewhere.

use std::ops::Range;

/// Bits per character of `text`, by how often each byte occurs in it.
fn entropy(text: &str) -> f64 {
    let mut counts = [0_u32; 256];
    for byte in text.bytes() {
        counts[usize::from(byte)] += 1;
    }
    let total = text.len().max(1) as f64;
    counts
        .iter()
        .filter(|count| **count > 0)
        .map(|count| {
            let share = f64::from(*count) / total;
            -share * share.log2()
        })
        .sum()
}

/// Bytes of `text` that belong to words: an optional capital and at least
/// `least` small letters. `SelfService2Config` is all words; in random base62
/// about a sixth of the letters fall into such runs by chance.
fn in_words(text: &str, least: usize) -> usize {
    let bytes = text.as_bytes();
    let (mut total, mut at) = (0, 0);
    while at < bytes.len() {
        let capital = usize::from(bytes[at].is_ascii_uppercase());
        let small = bytes[at + capital..]
            .iter()
            .take_while(|byte| byte.is_ascii_lowercase())
            .count();
        if small >= least {
            total += capital + small;
        }
        at += (capital + small).max(1);
    }
    total
}

fn has(text: &str, test: impl Fn(&u8) -> bool) -> bool {
    text.as_bytes().iter().any(test)
}

fn wordy(text: &str) -> bool {
    in_words(text, 3) * 2 > text.len()
}

/// A labelled value that is worth looking for elsewhere: long, mixed, and
/// neither words nor code nor an identifier that is no secret.
pub(super) fn is_random(value: &str) -> bool {
    let code = ["::", "->", "()", "..", "://"];
    value.len() >= 12
        && value.is_ascii()
        && has(value, u8::is_ascii_digit)
        && has(value, u8::is_ascii_alphabetic)
        && !has(value, |byte| b"(){}<>[] \\".contains(byte))
        && !code.iter().any(|part| value.contains(part))
        && !is_uuid(value)
        && !wordy(value)
        && entropy(value) >= 3.0
}

/// A value alone on its line that nobody typed: what `openssl rand` prints.
/// Digests are left alone by asking for both cases, and so are the names of
/// checksums and base64 of readable text.
pub(super) fn is_lone_secret(line: &str) -> bool {
    let body = line.trim_end_matches('=');
    (20..=128).contains(&line.len())
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"+/_~!@#$%^&*-".contains(&byte))
        && has(body, u8::is_ascii_lowercase)
        && has(body, u8::is_ascii_uppercase)
        && has(body, u8::is_ascii_digit)
        && !["sha1-", "sha256-", "sha384-", "sha512-"]
            .iter()
            .any(|name| line.starts_with(name))
        && in_words(body, 4) * 3 <= body.len()
        && entropy(line) >= 3.7
        && !encodes_text(line)
}

/// The parts of a path; `None` for what is none. Base64 has slashes too, but no
/// words between them.
pub(super) fn path_parts(value: &str) -> Option<impl Iterator<Item = Range<usize>>> {
    let parts = || {
        let mut start = 0;
        value.split('/').map(move |part| {
            let at = start..start + part.len();
            start = at.end + 1;
            at
        })
    };
    if !value.contains('/') {
        return None;
    }
    let is_word = |part: &str| part.len() >= 3 && wordy(part);
    let words = parts().map(|at| &value[at]).filter(|part| is_word(part));
    let (count, length) = words.fold((0, 0), |(count, length), part| {
        (count + 1, length + part.len())
    });
    let is_rooted = ["/", "~/", "./", "../"]
        .iter()
        .any(|root| value.starts_with(root));
    let could_be_named = |part: &str| part.len() <= 4 || is_word(part) || is_lone_secret(part);
    let is_path = count >= 2 && length >= 8
        || is_rooted && count >= 1 && parts().all(|at| could_be_named(&value[at]));
    is_path.then(parts)
}

/// Bytes at the start of a value that are a word with a sign after it: those of
/// `cache-` in the name of a folder say nothing about what follows.
pub(super) fn word_before(value: &str) -> usize {
    let is_sign = |byte: u8| b"-_.".contains(&byte);
    let words = value
        .bytes()
        .take_while(|byte| byte.is_ascii_lowercase() || is_sign(*byte))
        .count();
    let end = value[..words].bytes().rposition(is_sign);
    let end = end.map_or(0, |at| at + 1);
    if in_words(&value[..end], 4) > 0 {
        end
    } else {
        0
    }
}

/// What of a labelled value is worth looking for elsewhere. Of a path that is
/// not what other paths have in common with it.
pub(super) fn random_parts(value: &str) -> Vec<&str> {
    let parts: Vec<&str> = match path_parts(value) {
        Some(parts) => parts.map(|at| &value[at]).collect(),
        None => vec![value],
    };
    parts.into_iter().filter(|part| is_random(part)).collect()
}

/// Whether the start of `token` reads like the rest of a random value that
/// was cut: used only where nothing else says that two rows belong together.
pub(super) fn continues_random(token: &str) -> bool {
    token.len() >= 8
        && has(token, u8::is_ascii_digit)
        && has(token, u8::is_ascii_alphabetic)
        && !wordy(token)
}

/// One word as long as a value, with nothing else on the line.
pub(super) fn is_long_word(line: &str) -> bool {
    let word = line.trim_ascii();
    word.len() >= 16 && word.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Whether nobody would write `text` by hand: what is learned is looked for in
/// every terminal, and a word among it would be covered everywhere.
pub(super) fn is_no_word(text: &str) -> bool {
    let mixed = has(text, u8::is_ascii_digit)
        || text
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
    mixed && !wordy(text)
}

/// The end of `line` when the output stopped in the middle of something that
/// nobody could tell from a random value yet.
pub(super) fn half_token(line: &str) -> Option<Range<usize>> {
    let length = line
        .bytes()
        .rev()
        .take_while(|byte| is_token_byte(*byte) || *byte == b':')
        .count();
    let token = &line[line.len() - length..];
    let mixed = has(token, u8::is_ascii_digit)
        || (has(token, u8::is_ascii_uppercase) && has(token, u8::is_ascii_lowercase));
    (length >= 8 && mixed && !wordy(token)).then(|| line.len() - length..line.len())
}

/// A known fragment with the rest of the token it is in: a field that shows
/// only the end of a value goes on with letters nobody has seen before. `line`
/// is what the token cannot leave. Words next to the fragment stay.
pub(super) fn with_rest(
    text: &str,
    line: &Range<usize>,
    fragment: Range<usize>,
    base64: bool,
) -> Range<usize> {
    let goes_on = |byte: &&u8| {
        byte.is_ascii_alphanumeric() || b"_-".contains(byte) || (base64 && b"+/=".contains(byte))
    };
    let bytes = text.as_bytes();
    let before = bytes.get(line.start..fragment.start).unwrap_or_default();
    let after = bytes.get(fragment.end..line.end).unwrap_or_default();
    let before = before.iter().rev().take_while(goes_on).count();
    let after = after.iter().take_while(goes_on).count();
    let is_rest = |range: Range<usize>| text.get(range).is_some_and(|rest| in_words(rest, 4) == 0);
    let start = fragment.start - before;
    let end = fragment.end + after;
    let start = if is_rest(start..fragment.start) {
        start
    } else {
        fragment.start
    };
    let end = if is_rest(fragment.end..end) {
        end
    } else {
        fragment.end
    };
    start..end
}

pub(super) fn is_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

const TOKEN: [bool; 256] = {
    let mut token = [false; 256];
    let mut at = 0;
    while at < 256 {
        let byte = at as u8;
        token[at] =
            byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'_' | b'.' | b'-');
        at += 1;
    }
    token
};

/// A character of base64, of its URL form, or of a token.
#[inline]
pub(super) fn is_token_byte(byte: u8) -> bool {
    TOKEN[usize::from(byte)]
}

/// Bytes that `text` is base64 of, in either alphabet; `None` if it is not.
/// Bits that are left over do not matter: the end may be cut off.
pub(super) fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut held) = (0_u32, 0);
    for byte in text.trim_end_matches('=').bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            decoded.push((bits >> held) as u8);
        }
    }
    Some(decoded)
}

/// The text that `text` is base64 of, if a person can read it.
pub(super) fn decoded(text: &str) -> Option<String> {
    let decoded = from_base64(text)?;
    let readable = decoded
        .iter()
        .filter(|byte| matches!(byte, b' '..=b'~' | b'\n' | b'\r' | b'\t' | 0))
        .count();
    (!decoded.is_empty() && readable * 100 >= decoded.len() * 95).then(|| {
        let ascii = decoded
            .iter()
            .map(|byte| if byte.is_ascii() { *byte } else { b'?' });
        ascii.map(char::from).collect()
    })
}

/// Whether `text` is base64 of something a person can read.
fn encodes_text(text: &str) -> bool {
    decoded(text).is_some()
}

/// Whether `text`, base64 that begins with `-----BEGIN `, is a private key or
/// can still become one. Certificates and public keys are for everybody.
pub(super) fn encodes_key(text: &str) -> bool {
    let decoded = from_base64(&text[..text.len().min(64)]).unwrap_or_default();
    let name = decoded.get(11..).unwrap_or_default();
    let name: Vec<u8> = name
        .iter()
        .take_while(|byte| **byte != b'-')
        .copied()
        .collect();
    let has = |part: &[u8]| name.windows(part.len()).any(|window| window == part);
    ![&b"CERT"[..], b"PUBL", b"X509", b"SIG", b"PARAM", b"MESSAGE"]
        .iter()
        .any(|part| has(part))
}

/// A number with its unit, or a version: `120ms`, `3x`, `v1.20.3`, `0_usize`.
pub(super) fn is_measure(text: &str) -> bool {
    let number = text.trim_start_matches(['v', 'V', '+', '-', '~', '<', '>', '=']);
    let rest = number.trim_start_matches(|c: char| c.is_ascii_digit() || ".,:/_-".contains(c));
    rest.len() < number.len()
        && (rest.len() <= 3 || matches!(rest, "usize" | "isize"))
        && rest.bytes().all(|b| b.is_ascii_alphabetic() || b == b'%')
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod tests;
