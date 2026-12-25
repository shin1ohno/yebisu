//! Private keys printed over many lines. r1 finds a key block in one text; on
//! a screen its first line may be gone, its last one not there yet, and every
//! line in a box, behind a line number, a time or a `#`, or cut in two.

use super::{boxes::Piece, page::Page, shape};
use std::ops::Range;

/// Length of a line that is hidden without a look at its neighbours.
const FULL: usize = 16;
/// Length of a line that is taken for part of a key whose begin was seen on an
/// earlier page.
const WIDE: usize = 32;
/// Letters of a key that stand in one row with its first or last words.
const PART: usize = 4;

/// First lines that only private keys have: OpenSSH's own format, and the DER
/// of PKCS#1, PKCS#8 and SEC1 keys. Certificates and public keys differ. The
/// same in base64 once more, as kubectl prints them.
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
        || (line.starts_with("LS0tLS1CRUdJTi") && shape::encodes_key(line))
}

/// Where the words of a first line end.
fn begin(text: &str) -> Option<Range<usize>> {
    if text.starts_with("Private-Lines:") {
        return Some(0..text.len());
    }
    let start = text
        .find("-----BEGIN ")
        .or_else(|| text.find("---- BEGIN SSH2 "))?;
    let name = &text[start..];
    let end = name.find("PRIVATE KEY")? + "PRIVATE KEY".len();
    let rest = name[end..]
        .trim_start_matches(" BLOCK")
        .trim_start_matches([' ', '-']);
    Some(start..text.len() - rest.len())
}

/// Where a last line begins.
fn end(text: &str) -> Option<usize> {
    let at = text
        .find("-----END ")
        .or_else(|| text.find("---- END SSH2 "))?;
    text[at..].contains("PRIVATE KEY").then_some(at)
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
        "Subject:",
    ]
    .iter()
    .any(|name| text.starts_with(name))
}

/// What stands before a line, so that it can be known again before the next
/// one: numbers count on, and `grep` changes `:` into `-`.
fn lead(text: &str) -> String {
    let mut lead = String::new();
    for character in text.chars().take(80) {
        let sign = match character {
            '0'..='9' => '0',
            ':' => '-',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if !(matches!(sign, '0' | ' ') && lead.ends_with(sign)) {
            lead.push(sign);
        }
    }
    lead
}

/// Where `text` goes on behind the same words as `before`.
fn behind(text: &str, before: &str) -> Option<usize> {
    if before.is_empty() {
        return None;
    }
    let ends = text.char_indices().map(|(at, c)| at + c.len_utf8());
    let mut found = None;
    for end in ends.take(80) {
        let shown = lead(&text[..end]);
        if shown == before {
            found = Some(end);
        } else if found.is_some() || !before.starts_with(&shown) {
            break;
        }
    }
    // The blank before a line that is empty is not printed.
    found.or_else(|| (lead(text) == before.trim_end()).then_some(text.len()))
}

fn is_body(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)
}

/// The base64 at the end of a line, behind a line number, a file name, a
/// quotation or the sign of a difference or a comment.
fn body(text: &str) -> Option<Range<usize>> {
    let signs = ['"', '\'', '`', ',', ';', ' ', '$', '>', '*', '|', ')', '\\'];
    let shown = text.trim_end_matches(signs);
    // A string that goes on: `"…\n" +`.
    let shown = shown
        .strip_suffix('+')
        .filter(|rest| rest.trim_end().ends_with(['"', '\'']))
        .map_or(shown, |rest| rest.trim_end_matches(signs));
    let end = shown.trim_end_matches("\\n").trim_end_matches("\\r").len();
    let length = text.as_bytes()[..end]
        .iter()
        .rev()
        .take_while(|byte| is_body(**byte) || **byte == b'\\')
        .count();
    let start = end - length;
    // Line numbers, quotations and signs, or a file name before a colon.
    let gutter = &text[..start];
    let is_gutter = gutter.ends_with(':')
        || gutter
            .chars()
            .all(|c| c.is_ascii_digit() || " :-+>→│|\"'`\t#/*%;(".contains(c));
    (length > 0 && is_gutter).then_some(start..end)
}

/// The longest run of base64 in `text`.
fn longest(text: &str) -> Range<usize> {
    let mut longest = 0..0;
    let mut start = 0;
    for (at, byte) in text.bytes().chain(*b" ").enumerate() {
        if !is_body(byte) {
            if at - start > longest.len() {
                longest = start..at;
            }
            start = at + 1;
        }
    }
    longest
}

/// What a row can be to a key.
enum Row {
    Begin(Range<usize>),
    End(usize),
    /// Neither here nor there: a blank one, or a header.
    Between,
    Body(Range<usize>),
    Other,
}

/// Reads a row of a block whose rows begin like `before`.
fn read(text: &str, before: Option<&str>) -> Row {
    if let Some(words) = begin(text) {
        return Row::Begin(words);
    }
    if let Some(at) = end(text) {
        return Row::End(at);
    }
    let start = before.and_then(|before| behind(text, before));
    let rest = &text[start.unwrap_or(0)..];
    if !rest.bytes().any(|byte| byte.is_ascii_alphanumeric()) || is_header(rest) {
        return Row::Between;
    }
    if let Some(range) = body(text) {
        return Row::Body(range);
    }
    let run = longest(rest);
    let run = start.unwrap_or(0) + run.start..start.unwrap_or(0) + run.end;
    // Whatever stands around it, inside a block it is the key; behind the same
    // words a short one too.
    let alone = !text[run.end..].contains(|c: char| c.is_ascii_alphanumeric());
    let is_key = if run.len() >= FULL {
        shape::is_no_word(&text[run.clone()])
    } else {
        start == Some(run.start) && !run.is_empty() && alone
    };
    if is_key { Row::Body(run) } else { Row::Other }
}

/// One line of a key, or what could be one.
struct Unit {
    lane: usize,
    text: Range<usize>,
}

/// What was open when the last page ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Before {
    /// A block began on an earlier page of the same full-screen program.
    pub on_a_page: bool,
    /// The rows of the last page ended inside a block; what stands before each
    /// of its lines.
    pub lead: Option<String>,
}

impl Before {
    /// Nothing is open.
    pub fn is_nothing(&self) -> bool {
        !self.on_a_page && self.lead.is_none()
    }
}

/// What a page has of private keys.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Keys {
    /// Lines of keys; the flag marks the first one of a block, which begins
    /// like every other key.
    pub lines: Vec<(Range<usize>, bool)>,
    /// A block began and did not end: `Some(true)`; ended: `Some(false)`.
    pub open: Option<bool>,
    /// The page ends inside a block; what stands before each line of it.
    pub lead: Option<String>,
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

/// Finds the lines of private keys. `before` is what the pages before this one
/// left open; `known` are places that belong to values found before.
pub(super) fn find(page: &Page, pieces: &[Piece], before: &Before, known: &[Range<usize>]) -> Keys {
    let mut keys = Keys::default();
    let units = units(page, pieces);
    let mut lanes: Vec<usize> = units.iter().map(|unit| unit.lane).collect();
    lanes.sort_unstable();
    lanes.dedup();
    for lane in lanes {
        let units: Vec<&Unit> = units.iter().filter(|unit| unit.lane == lane).collect();
        let lane = Lane {
            page,
            hidden: vec![false; units.len()],
            units,
            keys: &mut keys,
        };
        lane.scan(before, known);
    }
    keys
}

/// The rows of one column.
struct Lane<'a> {
    page: &'a Page,
    units: Vec<&'a Unit>,
    hidden: Vec<bool>,
    keys: &'a mut Keys,
}

/// A block that is being read.
struct Block {
    lead: String,
    /// Its first line has not come yet.
    first: bool,
    /// It began on an earlier page, and nothing on this one belongs to it yet.
    unsure: bool,
}

impl Lane<'_> {
    fn text(&self, at: usize) -> &str {
        self.units
            .get(at)
            .map_or("", |unit| &self.page.text[unit.text.clone()])
    }

    fn hide(&mut self, at: usize, range: Range<usize>, first: bool) {
        self.hidden[at] = true;
        let start = self.units[at].text.start;
        let place = start + range.start..start + range.end;
        self.keys.lines.push((place, first));
    }

    /// The base64 of a row whose neighbours begin like `lead`.
    fn line(&self, at: usize, lead: &str) -> Option<Range<usize>> {
        match read(self.text(at), Some(lead)) {
            Row::Body(range) => Some(range),
            _ => None,
        }
    }

    fn scan(mut self, before: &Before, known: &[Range<usize>]) {
        let mut block = before.lead.as_ref().map(|lead| Block {
            lead: lead.clone(),
            first: false,
            unsure: true,
        });
        for at in 0..self.units.len() {
            let lead = block.as_ref().map(|block| block.lead.as_str());
            match read(self.text(at), lead) {
                Row::Begin(words) => block = self.begin(at, words),
                Row::End(start) => {
                    self.end(at, start, block.is_some_and(|block| !block.unsure));
                    block = None;
                }
                Row::Between => {}
                Row::Body(range) => block = self.body(at, range, block, before.on_a_page),
                Row::Other => block = block.filter(|block| block.unsure),
            }
        }
        if let Some(block) = block.filter(|block| !block.unsure) {
            self.keys.lead = Some(block.lead);
        }
        self.spread(known);
    }

    fn begin(&mut self, at: usize, words: Range<usize>) -> Option<Block> {
        let text = self.text(at);
        let lead = lead(&text[..words.start]);
        let is_whole = end(text).is_some();
        // The key can begin in the same row, its line ends written as `\n`.
        let part = longest(&text[words.end..]);
        if !is_whole && part.len() >= PART {
            let skip = usize::from(text[..words.end + part.start].ends_with('\\'));
            self.hide(
                at,
                words.end + part.start + skip..words.end + part.end,
                true,
            );
        }
        self.keys.open = Some(!is_whole);
        (!is_whole).then_some(Block {
            lead,
            first: part.len() < PART,
            unsure: false,
        })
    }

    fn end(&mut self, at: usize, start: usize, inside: bool) {
        let text = &self.text(at)[..start];
        let lead = lead(text);
        let shown = text.trim_end_matches("\\n").trim_end_matches("\\r");
        let tail = shown
            .bytes()
            .rev()
            .take_while(|byte| is_body(*byte))
            .count();
        if tail >= PART {
            self.hide(at, shown.len() - tail..shown.len(), false);
        }
        if !inside {
            // The begin is above the screen: go back from here.
            for before in (0..at).rev() {
                let Some(range) = self.line(before, &lead).filter(|_| !self.hidden[before]) else {
                    break;
                };
                self.hide(before, range, false);
            }
        }
        self.keys.open = Some(false);
    }

    fn body(
        &mut self,
        at: usize,
        range: Range<usize>,
        block: Option<Block>,
        on_a_page: bool,
    ) -> Option<Block> {
        let text = self.text(at);
        let value = &text[range.clone()];
        let new = |first| Block {
            lead: lead(&text[..range.start]),
            first,
            unsure: false,
        };
        let is_random =
            || shape::is_no_word(value) && !value.bytes().all(|b| b.is_ascii_hexdigit());
        let block = match block {
            Some(block) if !block.unsure => {
                let next = self.line(at + 1, &block.lead);
                let follows = || {
                    end(self.text(at + 1)).is_some() || next.is_some_and(|next| next.len() >= FULL)
                };
                // A short line is the last one, or half of one; or another text.
                let is_key = range.len() >= FULL || at + 1 == self.units.len() || follows();
                is_key.then_some(block)
            }
            _ if begins_key(value) => Some(new(true)),
            Some(block) if range.len() >= FULL && is_random() => Some(Block {
                unsure: false,
                ..block
            }),
            unsure => {
                if on_a_page && range.len() >= WIDE && is_random() {
                    self.hide(at, range, false);
                }
                return unsure;
            }
        };
        let block = block?;
        self.hide(at, range, block.first);
        Some(Block {
            first: false,
            ..block
        })
    }

    /// A line that was part of a key once says what the lines like it are.
    fn spread(&mut self, known: &[Range<usize>]) {
        for at in 0..self.units.len() {
            let text = self.text(at);
            let Row::Body(range) = read(text, None) else {
                continue;
            };
            let start = self.units[at].text.start;
            let (from, to) = (start + range.start, start + range.end);
            let is_known = known
                .iter()
                .any(|known| known.end.min(to).saturating_sub(known.start.max(from)) >= FULL);
            if range.len() < WIDE || !is_known {
                continue;
            }
            let lead = lead(&text[..range.start]);
            self.hidden[at] = true;
            self.near(at + 1..self.units.len(), &lead, range.len());
            self.near((0..at).rev(), &lead, range.len());
            if self.hidden.last() == Some(&true) {
                self.keys.lead.get_or_insert(lead);
            }
        }
    }

    /// Hides `rows` as long as they look like lines of the same key.
    fn near(&mut self, rows: impl Iterator<Item = usize>, lead: &str, length: usize) {
        for other in rows {
            let near = self.line(other, lead);
            let Some(near) = near.filter(|near| (8..=length).contains(&near.len())) else {
                break;
            };
            let same = near.len() == length;
            if !self.hidden[other] {
                self.hide(other, near, false);
            }
            if !same {
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
