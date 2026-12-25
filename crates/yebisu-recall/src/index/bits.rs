//! Lists of units: as few bits as they take, and sets to intersect them in.
//!
//! ```text
//! list    LEB128 of (units << 2 | form), then by form:
//!   0     the gaps between the numbers, LEB128
//!   1     bytes that follow (LEB128); the gaps, Rice coded
//!   2     a bitmap; nothing when every unit is in the list
//!   3     sixteen units at a time: LEB128 of (sixteens << 1 | is a bitmap), then
//!         nothing when it is all of them, a bitmap, or as form 1
//! ```
//!
//! Form 3 is for grams that are nearly everywhere: where exactly says little and
//! would cost a bit per unit. `units` is exact in every form.

use super::BAD;
use crate::{Result, codec::Reader};

const WHAT: &str = "index file";
/// Gaps that share a Rice parameter.
const GROUP: usize = 128;
/// Units that a coarse list takes as one.
const COARSE: usize = 16;

/// Numbers below `len`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Set {
    words: Vec<u64>,
    len: usize,
}

impl Set {
    pub fn empty(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
        }
    }

    pub fn full(len: usize) -> Self {
        let mut set = Self {
            words: vec![u64::MAX; len.div_ceil(64)],
            len,
        };
        set.trim();
        set
    }

    fn trim(&mut self) {
        let over = self.len % 64;
        if let Some(last) = self.words.last_mut().filter(|_| over > 0) {
            *last &= (1 << over) - 1;
        }
    }

    pub fn has(&self, at: usize) -> bool {
        let word = self.words.get(at / 64).copied().unwrap_or(0);
        word >> (at % 64) & 1 == 1
    }

    pub fn set(&mut self, at: usize) {
        if let Some(word) = self.words.get_mut(at / 64) {
            *word |= 1 << (at % 64);
        }
    }

    fn set_coarse(&mut self, at: usize) {
        if let Some(word) = self.words.get_mut(at / (64 / COARSE)) {
            *word |= 0xffff << (at % (64 / COARSE) * COARSE);
        }
    }

    pub fn and(&mut self, other: &Self) {
        for (word, other) in self.words.iter_mut().zip(&other.words) {
            *word &= other;
        }
    }

    pub fn count(&self) -> usize {
        self.words
            .iter()
            .map(|word| word.count_ones() as usize)
            .sum()
    }

    /// From the lowest.
    pub fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.words.iter().enumerate().flat_map(|(at, word)| {
            let mut rest = *word;
            std::iter::from_fn(move || {
                let bit = rest.trailing_zeros();
                (rest != 0).then(|| {
                    rest &= rest - 1;
                    (at * 64) as u32 + bit
                })
            })
        })
    }
}

/// A list as it stands in a file.
#[derive(Debug, Clone, Copy)]
pub(super) struct List<'a> {
    /// Units in the list.
    units: usize,
    form: Form<'a>,
}

#[derive(Debug, Clone, Copy)]
enum Form<'a> {
    Gaps(&'a [u8]),
    Rice(&'a [u8]),
    Bitmap(&'a [u8]),
    All,
    CoarseRice(&'a [u8], usize),
    CoarseBitmap(&'a [u8]),
}

impl<'a> List<'a> {
    /// Reads one, about units below `len`, without unpacking it.
    pub fn read(from: &mut Reader<'a>, len: usize) -> Result<Self> {
        let head = from.number(WHAT)?;
        let units = usize::try_from(head >> 2).map_err(|_| BAD)?;
        if units == 0 || units > len {
            return Err(BAD);
        }
        let form = match head & 3 {
            0 => {
                let mut ahead = from.clone();
                for _ in 0..units {
                    ahead.number(WHAT)?;
                }
                Form::Gaps(from.take(from.remaining() - ahead.remaining(), WHAT)?)
            }
            1 => Form::Rice(from.bytes(from.remaining(), WHAT)?),
            2 if units == len => Form::All,
            2 => Form::Bitmap(from.take(len.div_ceil(8), WHAT)?),
            _ => {
                let len = len.div_ceil(COARSE);
                let head = from.number(WHAT)?;
                let count = usize::try_from(head >> 1).map_err(|_| BAD)?;
                if count == 0 || count > len {
                    return Err(BAD);
                }
                if count == len {
                    Form::All
                } else if head & 1 == 1 {
                    Form::CoarseBitmap(from.take(len.div_ceil(8), WHAT)?)
                } else {
                    Form::CoarseRice(from.bytes(from.remaining(), WHAT)?, count)
                }
            }
        };
        Ok(Self { units, form })
    }

    /// The units, or a few more when the list is coarse. `len` is the one it was
    /// read with.
    pub fn unpack(&self, len: usize) -> Result<Set> {
        let mut set = Set::empty(len);
        match self.form {
            Form::All => return Ok(Set::full(len)),
            Form::Gaps(bytes) => {
                let mut from = Reader::new(bytes);
                let mut next = 0;
                for _ in 0..self.units {
                    let at = from.number(WHAT)?.saturating_add(next);
                    if at >= len as u64 {
                        return Err(BAD);
                    }
                    set.set(at as usize);
                    next = at + 1;
                }
            }
            Form::Rice(bytes) => unrice(bytes, self.units, len, |at| set.set(at))?,
            Form::Bitmap(bytes) => {
                for (word, bytes) in set.words.iter_mut().zip(bytes.chunks(8)) {
                    let mut full = [0; 8];
                    full[..bytes.len()].copy_from_slice(bytes);
                    *word = u64::from_le_bytes(full);
                }
            }
            Form::CoarseRice(bytes, count) => {
                unrice(bytes, count, len.div_ceil(COARSE), |at| set.set_coarse(at))?;
            }
            Form::CoarseBitmap(bytes) => {
                for at in 0..len.div_ceil(COARSE) {
                    if bytes
                        .get(at / 8)
                        .is_some_and(|byte| byte >> (at % 8) & 1 == 1)
                    {
                        set.set_coarse(at);
                    }
                }
            }
        }
        set.trim();
        Ok(set)
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// At least 57 of the bits that follow; zeros behind the end.
    fn peek(&self) -> u64 {
        let rest = self.bytes.get(self.at / 8..).unwrap_or_default();
        let word = match rest.first_chunk::<8>() {
            Some(bytes) => u64::from_le_bytes(*bytes),
            None => {
                let mut full = [0; 8];
                full[..rest.len()].copy_from_slice(rest);
                u64::from_le_bytes(full)
            }
        };
        word >> (self.at % 8)
    }

    /// Up to 31 bits.
    fn take(&mut self, bits: u32) -> u64 {
        let value = self.peek() & ((1 << bits) - 1);
        self.at += bits as usize;
        value
    }

    /// Zeros up to the next one, which is passed over.
    fn zeros(&mut self) -> Result<u64> {
        let mut zeros = 0;
        loop {
            let word = self.peek() & ((1 << 57) - 1);
            if word != 0 {
                self.at += word.trailing_zeros() as usize + 1;
                return Ok(zeros + u64::from(word.trailing_zeros()));
            }
            zeros += 57;
            self.at += 57;
            if self.at >= self.bytes.len() * 8 {
                return Err(BAD);
            }
        }
    }
}

fn unrice(bytes: &[u8], count: usize, len: usize, mut take: impl FnMut(usize)) -> Result<()> {
    let mut bits = Bits { bytes, at: 0 };
    let mut next = 0_u64;
    let mut left = count;
    while left > 0 {
        let low = bits.take(5) as u32;
        for _ in 0..left.min(GROUP) {
            // Neither part can overflow: a list has far fewer than 2^32 bits.
            let at = next + (bits.zeros()? << low) + bits.take(low);
            if at >= len as u64 {
                return Err(BAD);
            }
            take(at as usize);
            next = at + 1;
        }
        left = left.saturating_sub(GROUP);
    }
    if bits.at > bytes.len() * 8 {
        return Err(BAD);
    }
    Ok(())
}

#[cfg(feature = "write")]
pub(super) use pack::pack;

#[cfg(feature = "write")]
mod pack {
    use super::{COARSE, GROUP};
    use crate::codec::Writer;

    #[derive(Default)]
    struct Bits {
        out: Vec<u8>,
        held: u64,
        count: u32,
    }

    impl Bits {
        /// Up to 32 bits.
        fn put(&mut self, value: u64, bits: u32) {
            self.held |= value << self.count;
            self.count += bits;
            while self.count >= 8 {
                self.out.push(self.held as u8);
                self.held >>= 8;
                self.count -= 8;
            }
        }

        fn zeros(&mut self, mut zeros: u32) {
            while zeros >= 31 {
                self.put(0, 31);
                zeros -= 31;
            }
            self.put(1 << zeros, zeros + 1);
        }

        fn finish(mut self) -> Vec<u8> {
            if self.count > 0 {
                self.out.push(self.held as u8);
            }
            self.out
        }
    }

    fn rice(numbers: &[u32]) -> Vec<u8> {
        let mut bits = Bits::default();
        let mut gaps = [0; GROUP];
        let mut next = 0;
        for group in numbers.chunks(GROUP) {
            for (gap, at) in gaps.iter_mut().zip(group) {
                *gap = at - next;
                next = at + 1;
            }
            let gaps = &gaps[..group.len()];
            let sum: u64 = gaps.iter().map(|gap| u64::from(*gap)).sum();
            let near = (sum / group.len() as u64 + 1).ilog2();
            let cost = |low: u32| -> u64 {
                let bits = |gap: &u32| u64::from(gap >> low) + 1 + u64::from(low);
                gaps.iter().map(bits).sum()
            };
            let low = (near.saturating_sub(2)..=(near + 1).min(31))
                .min_by_key(|low| cost(*low))
                .unwrap_or(near);
            bits.put(u64::from(low), 5);
            for gap in gaps {
                bits.zeros(gap >> low);
                bits.put(u64::from(*gap) & ((1 << low) - 1), low);
            }
        }
        bits.finish()
    }

    fn bitmap(numbers: &[u32], len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len.div_ceil(8)];
        for at in numbers {
            bytes[*at as usize / 8] |= 1 << (at % 8);
        }
        bytes
    }

    /// Appends the shortest form of `units`, which rise and are below `len`.
    pub(in super::super) fn pack(
        units: &[u32],
        len: usize,
        may_be_coarse: bool,
        out: &mut Vec<u8>,
    ) {
        let head = |form: u64| (units.len() as u64) << 2 | form;
        if units.len() == len {
            return out.number(head(2));
        }
        if may_be_coarse && units.len() * 8 > len {
            let mut coarse: Vec<u32> = units.iter().map(|at| at / COARSE as u32).collect();
            coarse.dedup();
            let len = len.div_ceil(COARSE);
            let count = (coarse.len() as u64) << 1;
            out.number(head(3));
            let packed = rice(&coarse);
            if coarse.len() == len {
                out.number(count);
            } else if packed.len() < len.div_ceil(8) {
                out.number(count);
                out.bytes(&packed);
            } else {
                out.number(count | 1);
                out.extend(bitmap(&coarse, len));
            }
            return;
        }
        if units.len() <= 4 {
            out.number(head(0));
            let mut next = 0;
            for at in units {
                out.number(u64::from(at - next));
                next = at + 1;
            }
            return;
        }
        let packed = rice(units);
        if packed.len() < len.div_ceil(8) {
            out.number(head(1));
            out.bytes(&packed);
        } else {
            out.number(head(2));
            out.extend(bitmap(units, len));
        }
    }
}

#[cfg(all(test, feature = "write"))]
#[path = "bits_tests.rs"]
mod tests;
