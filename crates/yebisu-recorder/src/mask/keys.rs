//! Private keys printed over many lines. r1 finds a key block in one text; on
//! a screen its first line may be gone, its last one not there yet, and every
//! line in a box, behind a line number or cut in two.

use super::{boxes::Piece, page::Page};
use std::ops::Range;

/// Length of a line that is hidden without a look at its neighbours.
const FULL: usize = 16;
/// Length of a line that is taken for part of a key whose begin was seen on an
/// earlier page.
const WIDE: usize = 40;

/// First lines that only private keys have: OpenSSH's own format, and the DER
/// of PKCS#1, PKCS#8 and SEC1 keys. Certificates and public keys differ.
fn begins_key(line: &str) -> bool {
    const HEADS: &[&str] = &[
        "b3BlbnNzaC1rZXktdjE",
        "MHcCAQEE",
        "MHQCAQEE",
        "MIGkAgEB",
        "MC4CAQAwBQYDK2V",
        "MIGHAgEAMBMGByqGSM49",
        "MIG2AgEAMBAGByqGSM49",
    ];
    // The length of the key is written before the version, in two bytes.
    let der = |version: &str| {
        line.starts_with("MII") && line.get(6..).is_some_and(|rest| rest.starts_with(version))
    };
    HEADS.iter().any(|head| line.starts_with(head))
        || der("IBAAK")
        || der("IBADANBgkqhkiG9w0BAQEFAAS")
}

fn is_begin(text: &str) -> bool {
    (text.contains("-----BEGIN ") && text.contains("PRIVATE KEY"))
        || text.starts_with("Private-Lines:")
}

fn is_end(text: &str) -> bool {
    text.contains("-----END ") && text.contains("PRIVATE KEY")
}

/// Lines between the first one and the key itself.
fn is_header(text: &str) -> bool {
    [
        "Proc-Type:",
        "DEK-Info:",
        "Comment:",
        "Version:",
        "Hash:",
        "Charset:",
    ]
    .iter()
    .any(|name| text.starts_with(name))
}

/// The base64 at the end of a line, behind a line number, a file name, a
/// quotation or the sign of a difference.
fn body(text: &str) -> Option<Range<usize>> {
    let is_body = |byte: u8| byte.is_ascii_alphanumeric() || b"+/=\\".contains(&byte);
    let text = text.trim_end_matches(['"', '\'', ',', ';', ' ']);
    let end = text.trim_end_matches("\\n").trim_end_matches("\\r").len();
    let length = text.as_bytes()[..end]
        .iter()
        .rev()
        .take_while(|byte| is_body(**byte))
        .count();
    let start = end - length;
    // Line numbers, quotations and signs, or a file name before a colon.
    let gutter = &text[..start];
    let is_gutter = gutter.ends_with(':')
        || gutter
            .chars()
            .all(|c| c.is_ascii_digit() || " :-+>→│|\"'`\t".contains(c));
    (length > 0 && is_gutter).then_some(start..end)
}

/// One line of a key, or what could be one.
struct Unit {
    lane: usize,
    text: Range<usize>,
}

/// What a page has of private keys.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Keys {
    /// Lines of keys; the flag marks the first one of a block, which begins
    /// like every other key.
    pub lines: Vec<(Range<usize>, bool)>,
    /// A block began and did not end: `Some(true)`; ended: `Some(false)`.
    pub open: Option<bool>,
}

/// Lines that the terminal broke are one unit; other rows are as many as they
/// have pieces.
fn units(page: &Page, pieces: &[Piece]) -> Vec<Unit> {
    let mut units = Vec::new();
    for rows in page.lines() {
        if rows.len() > 1 {
            let bytes = page.bytes_of(&rows);
            let text = &page.text[bytes.clone()];
            let start = bytes.start + text.len() - text.trim_start().len();
            units.push(Unit {
                lane: 0,
                text: start..start + text.trim().len(),
            });
        } else {
            let first = pieces.partition_point(|piece| piece.row < rows.start);
            units.extend(
                pieces[first..]
                    .iter()
                    .take_while(|piece| piece.row == rows.start)
                    .map(|piece| Unit {
                        lane: piece.lane,
                        text: piece.text.clone(),
                    }),
            );
        }
    }
    units
}

/// Finds the lines of private keys. `continues` says that a block began on an
/// earlier page of a full-screen program and did not end; `known` are places
/// that belong to values found before.
pub(super) fn find(page: &Page, pieces: &[Piece], continues: bool, known: &[Range<usize>]) -> Keys {
    let mut keys = Keys::default();
    let units = units(page, pieces);
    let mut lanes: Vec<usize> = units.iter().map(|unit| unit.lane).collect();
    lanes.sort_unstable();
    lanes.dedup();
    for lane in lanes {
        let lane: Vec<&Unit> = units.iter().filter(|unit| unit.lane == lane).collect();
        scan(page, &lane, continues, known, &mut keys);
    }
    keys
}

fn scan(page: &Page, lane: &[&Unit], continues: bool, known: &[Range<usize>], keys: &mut Keys) {
    let text = |at: usize| {
        lane.get(at)
            .map_or("", |unit| &page.text[unit.text.clone()])
    };
    let line = |at: usize| {
        let start = lane.get(at)?.text.start;
        body(text(at)).map(|range| start + range.start..start + range.end)
    };
    let mut inside = false;
    let mut first = false;
    let mut hidden = vec![false; lane.len()];
    for at in 0..lane.len() {
        let shown = text(at);
        if is_begin(shown) {
            inside = !is_end(shown);
            first = inside;
            keys.open = Some(inside);
            continue;
        }
        if is_end(shown) {
            if !inside {
                // The begin is above the screen: go back from here.
                for before in (0..at).rev() {
                    let Some(range) = line(before).filter(|_| !hidden[before]) else {
                        break;
                    };
                    hidden[before] = true;
                    keys.lines.push((range, false));
                }
            }
            inside = false;
            keys.open = Some(false);
            continue;
        }
        let Some(range) = line(at) else {
            inside &= is_header(shown);
            continue;
        };
        if !inside && begins_key(&page.text[range.clone()]) {
            (inside, first) = (true, true);
        }
        let follows =
            || is_end(text(at + 1)) || line(at + 1).is_some_and(|next| next.len() >= FULL);
        let is_key = if inside {
            // A short line is the last one, or half of one; or another text.
            range.len() >= FULL || at + 1 == lane.len() || follows()
        } else {
            continues && range.len() >= WIDE && range.len() == shown.len()
        };
        if is_key {
            hidden[at] = true;
            keys.lines.push((range, first));
            first = false;
        } else {
            inside &= is_header(shown);
        }
    }
    // A line that was part of a key once says what the lines like it are.
    for at in 0..lane.len() {
        let Some(range) = line(at).filter(|range| range.len() >= WIDE) else {
            continue;
        };
        let is_known = known
            .iter()
            .any(|known| known.start < range.end && range.start + WIDE / 2 < known.end);
        if !is_known {
            continue;
        }
        hidden[at] = true;
        let mut spread = |others: &mut dyn Iterator<Item = usize>| {
            for other in others {
                let near = line(other);
                let Some(near) = near.filter(|near| (8..=range.len()).contains(&near.len())) else {
                    break;
                };
                let same = near.len() == range.len();
                if !hidden[other] {
                    hidden[other] = true;
                    keys.lines.push((near, false));
                }
                if !same {
                    break;
                }
            }
        };
        spread(&mut (at + 1..lane.len()));
        spread(&mut (0..at).rev());
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
