//! JavaScript may cut a string between the two halves of a character such as
//! an emoji and then writes `\ud83d` alone. No other language takes that for
//! text, but the question around it should still reach a person.

const REPLACEMENT: &[u8] = br"\ufffd";
/// `\u` and four digits.
const LENGTH: usize = 6;

/// The number of the `\u....` at the start of `json`.
fn unit(json: &[u8]) -> Option<u16> {
    let digits = json.get(..LENGTH)?.strip_prefix(br"\u")?;
    let digits = std::str::from_utf8(digits).ok()?;
    let plain = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    plain
        .then(|| u16::from_str_radix(digits, 16).ok())
        .flatten()
}

/// `json` with a replacement for every half that stands alone, or `None` when
/// there is none.
pub(super) fn halves(json: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(json.len());
    let mut found = false;
    let mut rest = json;
    while let Some(at) = rest.iter().position(|byte| *byte == b'\\') {
        out.extend_from_slice(&rest[..at]);
        rest = &rest[at..];
        let length = match unit(rest) {
            Some(0xd800..=0xdbff) if matches!(unit(&rest[LENGTH..]), Some(0xdc00..=0xdfff)) => {
                2 * LENGTH
            }
            Some(0xd800..=0xdfff) => {
                found = true;
                out.extend_from_slice(REPLACEMENT);
                rest = &rest[LENGTH..];
                continue;
            }
            Some(_) => LENGTH,
            // Two at once, so that the second backslash of `\\` starts nothing.
            None => rest.len().min(2),
        };
        out.extend_from_slice(&rest[..length]);
        rest = &rest[length..];
    }
    out.extend_from_slice(rest);
    found.then_some(out)
}
