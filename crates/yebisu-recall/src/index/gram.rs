//! Which short pieces of a text are indexed.
//!
//! Every character starts a gram of one, two and three characters. One of three
//! or four that is *frequent* in the file also gives the one that is a character
//! longer: common letters say little about where a phrase is. Which are frequent
//! is found out for each file and stored in it, so that who reads it takes a
//! phrase apart in the same way.
//!
//! Two more kinds say what those cannot: a sign with the characters beside it,
//! and how long a row of one character is.

#[cfg(feature = "write")]
use super::marked::END;
use super::marked::is_mark;

/// Characters of the longest gram.
pub(super) const LONGEST: usize = 5;
/// Bits of a stem: the first ones tell the gram's first character, so that a
/// share of the stems is a share of the places in a text where one starts. The
/// others tell the rest. Two grams with one stem cost a look, not a false hit.
pub(super) const STEM_BITS: u32 = 31;
const HEAD_BITS: u32 = 8;

const SEED: u64 = 0x2d35_8dcc_aa6c_78a5;
/// More beginnings: for what stands before a sign, behind it, and on both sides;
/// and for rows.
const BEFORE: u64 = 0x8bb8_4b93_962e_acc9;
const BEHIND: u64 = 0x4b33_a62e_d433_d4a3;
const ROW: u64 = 0x1fc0_7f5a_39e1_6b2d;
const ACROSS: u64 = 0x5be0_cd19_137e_2179;
/// Characters taken together with a sign beside them.
const BESIDE: usize = 3;
/// Rows of one character are told apart from this length on, by powers of two.
/// The last one is a whole [`super::marked::LEAD`].
const ROWS: [usize; 4] = [8, 16, 32, 64];

fn extend(hash: u64, c: char) -> u64 {
    let wide = u128::from(hash ^ u64::from(u32::from(c)))
        .wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835);
    (wide >> 64) as u64 ^ wide as u64
}

/// A gram on its way: the hash of its characters, and its head.
#[derive(Clone, Copy)]
struct Gram {
    hash: u64,
    head: u32,
}

impl Gram {
    fn new(seed: u64, first: char) -> Self {
        Self {
            hash: extend(seed, first),
            head: (extend(SEED, first) >> (64 - HEAD_BITS)) as u32,
        }
    }

    fn stem(self) -> u32 {
        self.head << (STEM_BITS - HEAD_BITS) | (self.hash >> (64 + HEAD_BITS - STEM_BITS)) as u32
    }

    /// A stem, and whether its list may be stored in coarse steps.
    fn key(self, may_be_coarse: bool) -> u32 {
        self.stem() << 1 | u32::from(may_be_coarse)
    }
}

/// Calls `take` with the key and the length of the grams at the start of `text`.
fn grams(text: &[char], frequent: impl Fn(u32) -> bool, mut take: impl FnMut(u32, usize)) {
    let Some((first, rest)) = text.split_first() else {
        return;
    };
    let mut gram = Gram::new(SEED, *first);
    take(gram.key(true), 1);
    for (at, c) in rest.iter().take(LONGEST - 1).enumerate() {
        gram.hash = extend(gram.hash, *c);
        let is_frequent = at > 0 && frequent(gram.stem());
        take(gram.key(at == 0 || is_frequent), at + 2);
        if at > 0 && !is_frequent {
            break;
        }
    }
}

/// The stem of a gram.
#[cfg(feature = "write")]
pub(super) fn stem_of(text: &[char]) -> u32 {
    let Some((first, rest)) = text.split_first() else {
        return 0;
    };
    let mut gram = Gram::new(SEED, *first);
    gram.hash = rest.iter().fold(gram.hash, |hash, c| extend(hash, *c));
    gram.stem()
}

/// Calls `take` with every text of `marked`, without the marks for signs.
#[cfg(feature = "write")]
pub(super) fn texts(marked: &str, held: &mut Vec<char>, mut take: impl FnMut(&[char])) {
    for text in marked.split(END) {
        held.clear();
        held.extend(text.chars().filter(|c| !is_mark(*c)));
        take(held);
    }
}

/// Calls `take` with every key of `marked` that is in `keys`, as often as it is
/// there.
#[cfg(feature = "write")]
pub(super) fn each(
    marked: &str,
    held: &mut Vec<char>,
    keys: &std::ops::RangeInclusive<u32>,
    frequent: impl Fn(u32) -> bool,
    mut take: impl FnMut(u32),
) {
    let head = |key: &u32| key >> (STEM_BITS + 1 - HEAD_BITS);
    let heads = head(keys.start())..=head(keys.end());
    let mut take = |key: u32, _: usize| {
        if keys.contains(&key) {
            take(key);
        }
    };
    texts(marked, held, |text| {
        for (from, c) in text.iter().enumerate() {
            // Most characters are passed over at once.
            if heads.contains(&Gram::new(SEED, *c).head) {
                grams(&text[from..], &frequent, &mut take);
            }
        }
        rows(text, &mut take);
    });
    if marked.contains(is_mark) {
        marked.split(END).for_each(|text| signs(text, &mut take));
    }
}

/// Calls `take` with a key for every row of one character, and for each length
/// that it reaches; and with that length.
fn rows(text: &[char], mut take: impl FnMut(u32, usize)) {
    for row in text.chunk_by(|a, b| a == b) {
        let Some(c) = row.first() else {
            continue;
        };
        for (step, len) in ROWS.iter().enumerate() {
            if row.len() < *len {
                break;
            }
            take(Gram::new(ROW + step as u64, *c).key(false), *len);
        }
    }
}

/// Calls `take` with keys for what stands beside each row of signs: up to three
/// characters on either side with the sign next to them, and with their number;
/// and the two characters next to it with its first and last sign.
fn signs(text: &str, mut take: impl FnMut(u32, usize)) {
    let mut beside = |seed: u64, sign: char, near: &mut dyn Iterator<Item = char>| {
        let mut near = near.take_while(|c| !is_mark(*c)).take(BESIDE);
        let first = near.next()?;
        let mut gram = Gram::new(extend(seed, sign), first);
        take(gram.key(true), 1);
        for (at, c) in near.enumerate() {
            gram.hash = extend(gram.hash, c);
            take(gram.key(false), at + 2);
        }
        Some(first)
    };
    let mut was = ' ';
    // The character before the signs, and the first of them.
    let mut before = None;
    let mut across = Vec::new();
    for (at, c) in text.char_indices() {
        if is_mark(c) && !is_mark(was) {
            let first = beside(BEFORE, c, &mut text[..at].chars().rev());
            before = first.map(|first| (first, c));
        }
        if !is_mark(c) && is_mark(was) {
            beside(BEHIND, was, &mut text[at..].chars());
            if let Some((first, sign)) = before.take() {
                let mut gram = Gram::new(extend(extend(ACROSS, sign), was), first);
                gram.hash = extend(gram.hash, c);
                across.push(gram.key(false));
            }
        }
        was = c;
    }
    across.into_iter().for_each(|key| take(key, 1));
}

/// What a unit must hold for a phrase to end in it.
#[derive(Debug, Default)]
pub(super) struct Wanted {
    /// From both ends and the middle towards what lies between, so that the
    /// first few say the most.
    pub grams: Vec<u32>,
    /// And for its signs to be there too.
    pub signs: Vec<u32>,
}

/// Takes a phrase apart as `each` took the text.
pub(super) fn wanted(marked: &str, frequent: impl Fn(u32) -> bool) -> Wanted {
    let text: Vec<char> = marked.chars().filter(|c| !is_mark(*c)).collect();
    let mut keys = Vec::new();
    let mut covered = 0;
    for from in 0..text.len() {
        let mut longest = (0, 0);
        grams(&text[from..], &frequent, |key, len| {
            longest = (key, from + len)
        });
        // One inside another says nothing new.
        let (key, end) = longest;
        if end > covered {
            covered = end;
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    // What says the most comes first: a long row, then the phrase from end to
    // end. Of several lengths or numbers the greatest implies the others.
    let mut wanted = Wanted::default();
    rows(&text, |key, len| {
        greatest(&mut wanted.grams, key, len == ROWS[0])
    });
    wanted.grams.extend(spread(&keys));
    signs(marked, |key, number| {
        greatest(&mut wanted.signs, key, number == 1)
    });
    wanted
}

/// The grams at so many places of a text, from both ends and the middle. The text
/// goes on behind the last of them.
pub(super) fn some_of(text: &[char], places: usize, frequent: impl Fn(u32) -> bool) -> Vec<u32> {
    let starts = (text.len() + 1).saturating_sub(LONGEST);
    let places = places.min(starts);
    let mut keys = Vec::with_capacity(places);
    for place in 0..places {
        let from = place * starts / places;
        let mut longest = 0;
        grams(&text[from..], &frequent, |key, _| longest = key);
        if !keys.contains(&longest) {
            keys.push(longest);
        }
    }
    spread(&keys)
}

/// Adds a key that starts anew or takes the place of the one before.
fn greatest(keys: &mut Vec<u32>, key: u32, is_new: bool) {
    match keys.last_mut().filter(|_| !is_new) {
        Some(last) => *last = key,
        None => keys.push(key),
    }
}

/// The first, the middle, the quarters, the eighths ...
fn spread(keys: &[u32]) -> Vec<u32> {
    let width = keys.len().next_power_of_two();
    let bits = width.trailing_zeros();
    (0..width)
        .filter_map(|at| {
            let turned = at.reverse_bits().checked_shr(usize::BITS - bits);
            keys.get(turned.unwrap_or(0)).copied()
        })
        .collect()
}

#[cfg(all(test, feature = "write"))]
#[path = "gram_tests.rs"]
mod tests;
