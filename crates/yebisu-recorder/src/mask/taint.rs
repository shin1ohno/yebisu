//! What was found stays known, in memory only: a token seen whole once is
//! recognised later in pieces, in every terminal of this host.
//!
//! Kept are not the values but all their runs of eight bytes, mixed with a key.
//! Everything is wiped when it is dropped or forgotten.

use super::{page::is_frame, paths::is_folder, shape::is_token_byte, t1::public_prefix};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use std::{
    collections::{VecDeque, hash_map::RandomState},
    hash::BuildHasher,
    ops::Range,
};
use zeroize::{Zeroize, Zeroizing};

/// Characters of the shortest fragment that is looked for.
pub(super) const WINDOW: usize = 8;
/// Different bytes a window needs. A run of `AAAAAAAA` is in every key block
/// and proves nothing.
const MIN_DIFFERENT: u32 = 5;
/// Windows remembered; the oldest values go first. A token has 40 to 150, and
/// five times as many with its copies in base64 and in digits.
const MAX_WINDOWS: usize = 1 << 18;
/// Bytes of one value that are remembered.
const MAX_VALUE: usize = 4 << 10;
/// Marks a window of a private key.
const KEY_LINE: u64 = 1;
/// The filter has 64 bits a word, and at least 16 bits for each window.
const FILTER_WORDS: usize = 1 << 12;
/// Bytes of a value whose encoded copies are looked for.
const MAX_ENCODED: usize = 512;

/// Text that every key of a kind begins with, and public keys too.
const PUBLIC: &[&str] = &[
    "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZWQyNTUxOQAAACA",
    "b3BlbnNzaC1rZXktdjEAAAAACmFlczI1Ni1jdHIAAAAGYmNyeXB0AAAAGAAAABA",
    "IBADANBgkqhkiG9w0BAQEFAASC",
    "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEA",
    "BgkqhkiG9w0BAQsFADA",
    "AgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg",
    "MC4CAQAwBQYDK2VwBCIEI",
];

pub(super) struct Memory {
    key: u64,
    /// Open addressing; 0 is an empty slot.
    slots: Vec<u64>,
    /// One bit per window, by other bits of its hash: most text stops here.
    filter: Vec<u64>,
    /// Windows of [`PUBLIC`], in order.
    public: Vec<u64>,
    /// The windows of each value, oldest first.
    values: VecDeque<Zeroizing<Vec<u64>>>,
    count: usize,
    /// Grows with every new value.
    generation: u64,
}

impl Memory {
    pub fn new(key: &[u8]) -> Self {
        let mut public: Vec<u64> = PUBLIC
            .iter()
            .flat_map(|text| windows(text.as_bytes()))
            .collect();
        public.sort_unstable();
        Self {
            public,
            key: RandomState::new().hash_one(key) | 1,
            slots: Vec::new(),
            filter: vec![0; FILTER_WORDS],
            values: VecDeque::new(),
            count: 0,
            generation: 0,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Bijective but for the last bit, which stays free for [`KEY_LINE`]: two
    /// windows share a slot's value once in a very long time.
    fn mix(&self, window: u64) -> u64 {
        let mixed = (window ^ self.key).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        ((mixed ^ (mixed >> 29)) & !KEY_LINE).max(2)
    }

    fn filter_place(&self, mixed: u64) -> (usize, u64) {
        let bit = mixed as usize & (self.filter.len() * 64 - 1);
        (bit / 64, 1 << (bit % 64))
    }

    fn slot(&self, mixed: u64) -> usize {
        (mixed.wrapping_mul(0xd6e8_feb8_6659_fd93) >> 32) as usize & (self.slots.len() - 1)
    }

    /// Whether a window is known, and if so, whether from a private key.
    fn has(&self, mixed: u64) -> Option<bool> {
        let (word, bit) = self.filter_place(mixed);
        if self.filter[word] & bit == 0 || self.slots.is_empty() {
            return None;
        }
        let mut at = self.slot(mixed);
        loop {
            match self.slots[at] {
                0 => return None,
                known if known & !KEY_LINE == mixed => return Some(known & KEY_LINE != 0),
                _ => at = (at + 1) & (self.slots.len() - 1),
            }
        }
    }

    fn put(&mut self, entry: u64) {
        let mixed = entry & !KEY_LINE;
        let (word, bit) = self.filter_place(mixed);
        self.filter[word] |= bit;
        let mut at = self.slot(mixed);
        while self.slots[at] != 0 && self.slots[at] & !KEY_LINE != mixed {
            at = (at + 1) & (self.slots.len() - 1);
        }
        self.slots[at] |= entry;
    }

    /// Remembers `value`, whose first `public` bytes are no secret. A line of a
    /// private key says what the lines next to it are; other values do not.
    /// The answer is whether anything in it was new.
    pub fn learn(&mut self, value: &str, public: usize, key_line: bool) -> bool {
        let value = &value.as_bytes()[..value.len().min(MAX_VALUE)];
        // Four secret bytes make a window worth keeping.
        let first = (public + 4).saturating_sub(WINDOW);
        let mut new = Zeroizing::new(Vec::new());
        self.collect(value, first, if key_line { KEY_LINE } else { 0 }, &mut new);
        self.keep(new)
    }

    /// Remembers what `value` looks like in base64, wherever it begins there,
    /// and as a row of digits: `echo $TOKEN | base64` is the token too.
    pub fn learn_encoded(&mut self, value: &str, public: usize) {
        let secret = value.as_bytes().get(public..).unwrap_or_default();
        let secret = &secret[..secret.len().min(MAX_ENCODED)];
        let mut new = Zeroizing::new(Vec::new());
        for before in 0..3 {
            let mut padded = Zeroizing::new(vec![0; before]);
            padded.extend_from_slice(secret);
            let text = Zeroizing::new(STANDARD_NO_PAD.encode(&*padded));
            // The first characters and the last one depend on what is around.
            let end = text.len() - usize::from(!text.len().is_multiple_of(4));
            let shown = text.get(..end).unwrap_or_default();
            self.collect(
                shown.as_bytes(),
                before + usize::from(before > 0),
                0,
                &mut new,
            );
        }
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let digits = secret
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 15])
            .map(|digit| DIGITS[usize::from(digit)]);
        let digits: Zeroizing<Vec<u8>> = Zeroizing::new(digits.collect());
        self.collect(&digits, 0, 0, &mut new);
        self.keep(new);
    }

    /// Adds the windows of `value` that prove something and are not known yet.
    fn collect(&self, value: &[u8], first: usize, mark: u64, new: &mut Vec<u64>) {
        for window in windows(value).skip(first) {
            if different(window) < MIN_DIFFERENT
                || is_word(window)
                || self.public.binary_search(&window).is_ok()
            {
                continue;
            }
            let mixed = self.mix(window);
            if self.has(mixed).is_none() {
                new.push(mixed | mark);
            }
        }
    }

    fn keep(&mut self, mut new: Zeroizing<Vec<u64>>) -> bool {
        new.sort_unstable();
        new.dedup();
        if new.is_empty() {
            return false;
        }
        self.count += new.len();
        self.values.push_back(new);
        self.generation += 1;
        if self.count > MAX_WINDOWS || self.count * 2 > self.slots.len() {
            self.rebuild();
        } else {
            let value = self.values.pop_back().unwrap_or_default();
            for mixed in value.iter() {
                self.put(*mixed);
            }
            self.values.push_back(value);
        }
        true
    }

    /// Makes room: a larger table, or one without the oldest values.
    fn rebuild(&mut self) {
        // Half of it, so that this seldom happens while new values pour in.
        while self.count > MAX_WINDOWS / 2 {
            let Some(oldest) = self.values.pop_front() else {
                break;
            };
            self.count -= oldest.len();
        }
        let size = (self.count * 4).next_power_of_two().max(1 << 10);
        if self.slots.len() == size {
            self.slots.fill(0);
            self.filter.fill(0);
        } else {
            self.slots.zeroize();
            self.slots = vec![0; size];
            self.filter.zeroize();
            self.filter = vec![0; (size / 8).max(FILTER_WORDS)];
        }
        let values = std::mem::take(&mut self.values);
        for mixed in values.iter().flat_map(|value| value.iter()) {
            self.put(*mixed);
        }
        self.values = values;
    }

    /// Calls `found` with every range of `text` that consists of remembered
    /// windows, on character bounds, and whether it is of a private key.
    pub fn find(&self, text: &str, mut found: impl FnMut(Range<usize>, bool)) {
        if self.count == 0 {
            return;
        }
        let mut hit: Option<(Range<usize>, bool)> = None;
        for (at, window) in windows(text.as_bytes()).enumerate() {
            let Some(key_line) = self.has(self.mix(window)) else {
                continue;
            };
            let range = at..at + WINDOW;
            match &mut hit {
                Some((last, key)) if range.start <= last.end => {
                    last.end = range.end;
                    *key |= key_line;
                }
                _ => {
                    if let Some((last, key)) = hit.replace((range, key_line)) {
                        found(whole(text, last), key);
                    }
                }
            }
        }
        if let Some((last, key)) = hit {
            found(whole(text, last), key);
        }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.slots.zeroize();
        self.filter.zeroize();
        self.key.zeroize();
    }
}

fn whole(text: &str, range: Range<usize>) -> Range<usize> {
    text.floor_char_boundary(range.start)..text.ceil_char_boundary(range.end)
}

/// Every run of eight bytes, in order.
fn windows(bytes: &[u8]) -> impl Iterator<Item = u64> + '_ {
    let (head, rest) = bytes.split_at(bytes.len().min(WINDOW - 1));
    let start = head
        .iter()
        .fold(0_u64, |window, byte| (window << 8) | u64::from(*byte));
    rest.iter().scan(start, |window, byte| {
        *window = (*window << 8) | u64::from(*byte);
        Some(*window)
    })
}

fn different(window: u64) -> u32 {
    let bytes = window.to_be_bytes();
    let mut different = 0;
    for (at, byte) in bytes.iter().enumerate() {
        different += u32::from(!bytes[..at].contains(byte));
    }
    different
}

/// A value found on this terminal not long ago, with the words before it. The
/// same words with the start of the same value are a draft of it: what was on
/// the screen while somebody typed.
#[derive(Clone)]
pub(super) struct Draft {
    left: Zeroizing<String>,
    start: Zeroizing<String>,
    end: Zeroizing<String>,
    /// Its form says that it is a secret: a few letters of its end are enough
    /// to know the rest of a word by.
    known: bool,
}

/// Characters of the words before a value that have to be the same.
const LEFT: usize = 16;
/// Characters at the start and at the end of a value that are compared.
const COMPARED: usize = 200;
/// Letters of the end of a value that a narrow field may keep on the screen.
const TAIL: usize = 4;
/// Letters that two different words seldom begin with.
const MIN_START: usize = 4;

/// Bytes of `more`, which follows a value, that can belong to it. A folder can have
/// the value for its name; what comes behind it is the path and no secret.
fn before_folders(more: &str) -> usize {
    let goes_on = |at: usize| {
        let next = more[at + 1..].split(['/', '.']).next();
        next.is_some_and(is_folder)
    };
    let mut signs = more.match_indices(['/', '.']).map(|(at, _)| at);
    signs.find(|at| goes_on(*at)).unwrap_or(more.len())
}

/// Eight letters of one word, or of the words in a path, which can begin with capitals;
/// or nothing but capitals.
fn is_word(window: u64) -> bool {
    let all = window.to_be_bytes();
    let begins = |at: usize| at == 0 || all[at - 1] == b'/';
    all.iter().enumerate().all(|(at, byte)| {
        byte.is_ascii_lowercase() || *byte == b'/' || (byte.is_ascii_uppercase() && begins(at))
    }) || all.iter().all(u8::is_ascii_uppercase)
}

/// A place that belongs to a value found before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Echo {
    pub range: Range<usize>,
    /// It goes on where the value ended: this is the longer value.
    pub grown: bool,
}

impl Draft {
    pub fn new(line: &str, at: &Range<usize>, known: bool) -> Self {
        let left = &line[..at.start];
        let from = left
            .char_indices()
            .rev()
            .nth(LEFT - 1)
            .map_or(0, |(from, _)| from);
        let value = &line[at.clone()];
        let end = value.ceil_char_boundary(value.len().saturating_sub(COMPARED));
        Self {
            left: Zeroizing::new(left[from..].to_owned()),
            start: Zeroizing::new(value.chars().take(COMPARED).collect()),
            end: Zeroizing::new(value[end..].to_owned()),
            known,
        }
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.left == other.left && self.start == other.start && self.end == other.end
    }

    pub fn is_known(&self) -> bool {
        self.known
    }

    /// Texts of which a line has at least one if [`find`](Self::find) finds
    /// anything in it that not everybody knows, or more than three letters.
    pub fn signs(&self) -> impl Iterator<Item = &str> {
        let start = if self.left.is_empty() {
            // One letter more than what every such token begins with.
            let public = public_prefix(&self.start).min(self.start.len());
            let least = self.start.char_indices().nth(MIN_START);
            let least = least.map_or(self.start.len(), |(at, _)| at);
            let end = (public + 1).max(least).min(self.start.len());
            &self.start[..self.start.ceil_char_boundary(end)]
        } else {
            self.left.as_str()
        };
        let tail = self.has_tail().then(|| self.tail());
        [Some(start), tail].into_iter().flatten()
    }

    fn has_tail(&self) -> bool {
        self.known && self.end.len() >= WINDOW && self.end.is_ascii()
    }

    fn tail(&self) -> &str {
        &self.end[self.end.len() - TAIL..]
    }

    /// Looks in `line` for a start of the value after the same words, and for
    /// a word that begins with the end of the value.
    pub fn find(&self, line: &str, mut found: impl FnMut(Echo)) {
        // Fewer words mean that the line, or its box, began there.
        let is_start = |at: usize| {
            line[..at]
                .chars()
                .next_back()
                .is_none_or(|before| before.is_whitespace() || is_frame(before))
        };
        // Places inside the last one say nothing new.
        let mut done = 0;
        let mut check = |at: usize, least: usize| {
            if at >= done
                && let Some(echo) = self.start_at(line, at, least)
            {
                done = echo.range.end;
                found(echo);
            }
        };
        if self.left.is_empty() {
            check(0, 1);
            let start: String = self.start.chars().take(MIN_START).collect();
            for (at, _) in line.match_indices(&start).filter(|(at, _)| is_start(*at)) {
                check(at, MIN_START);
            }
        } else {
            let whole = self.left.chars().count() == LEFT;
            for (at, left) in line.match_indices(self.left.as_str()) {
                if whole || is_start(at) {
                    check(at + left.len(), 1);
                }
            }
        }
        if self.has_tail() {
            self.tails(line, &mut found);
        }
    }

    fn start_at(&self, line: &str, start: usize, least: usize) -> Option<Echo> {
        let rest = &line[start..];
        let (mut common, mut ends) = (0, 0);
        for (shown, known) in rest.chars().zip(self.start.chars()) {
            if shown != known {
                break;
            }
            common += 1;
            ends += shown.len_utf8();
        }
        // A few letters are the start of the value only if nothing follows them:
        // whoever types stands at the end. `A` begins sentences too.
        let mut after = rest[ends..].chars().take_while(|next| !is_frame(*next));
        if common < least || (common < MIN_START && !after.all(char::is_whitespace)) {
            return None;
        }
        let grown = common == self.start.chars().count();
        let is_more = |byte: &u8| {
            if grown {
                is_token_byte(*byte)
            } else {
                byte.is_ascii_graphic()
            }
        };
        // What was typed there before a correction goes too.
        let more = rest.as_bytes()[ends..].iter().take(MAX_VALUE);
        let mut more = more.take_while(|byte| is_more(byte)).count();
        // A password that only its label gave away can have words in it.
        if grown && self.known {
            more = before_folders(&rest[ends..ends + more]);
        }
        Some(Echo {
            range: start..start + ends + more,
            grown: grown && more > 0,
        })
    }

    fn tails(&self, line: &str, found: &mut impl FnMut(Echo)) {
        let tail = self.tail();
        let mut done = 0;
        for (at, _) in line.match_indices(tail) {
            if at < done {
                continue;
            }
            let bytes = line.as_bytes();
            let is_part = |byte: &&u8| is_token_byte(**byte);
            // A longer word cannot begin with the end of the value.
            let before = bytes[..at].iter().rev().take(self.end.len());
            let start = at - before.take_while(is_part).count();
            if self.end.ends_with(&line[start..at + TAIL]) {
                let more = bytes[at..].iter().take(MAX_VALUE);
                let more = more.take_while(is_part).count();
                // A value can end in signs that no token has.
                let end = match line.get(at + TAIL..at + more) {
                    Some(more) => at + TAIL + before_folders(more),
                    None => at + more,
                };
                done = end;
                found(Echo {
                    range: start..end,
                    grown: end > at + TAIL,
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "taint_tests.rs"]
mod tests;
