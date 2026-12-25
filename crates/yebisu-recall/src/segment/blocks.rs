//! How much one zstd block unpacks to, known before it is unpacked.
//!
//! ruzstd 0.8.3 does not limit what a compressed block grows to: 128 KiB of
//! hostile sequences make it write 8 GB. RFC 8878 allows 128 KiB per block, so
//! this reads the block's sequences first and adds up their match lengths.
//! It unpacks nothing itself.

use crate::{Error, Result, codec::Reader};

/// The most one block may hold, compressed or not (RFC 8878, 3.1.1.2.4).
const MAX_BLOCK: usize = 128 << 10;
const WHAT: &str = "segment body";

/// One block at the start of the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// Bytes it unpacks to, at most 128 KiB.
    pub unpacked: usize,
    pub last: bool,
}

/// The tables of the last block that had sequences; the next may repeat them.
#[derive(Debug, Default)]
pub struct Blocks {
    literals: Table,
    offsets: Table,
    matches: Table,
}

impl Blocks {
    /// Measures the block `rest` starts with. Blocks must be given in order.
    pub fn measure(&mut self, rest: &[u8]) -> Result<Block> {
        let mut from = Reader::new(rest);
        let [a, b, c] = from.array(WHAT)?;
        let header = u32::from_le_bytes([a, b, c, 0]);
        let size = (header >> 3) as usize;
        if size > MAX_BLOCK {
            return Err(too_large(size));
        }
        let unpacked = match (header >> 1) & 3 {
            0 | 1 => size,
            2 => self.compressed(from.take(size, WHAT)?)?,
            _ => return Err(Error::Invalid(WHAT)),
        };
        Ok(Block {
            unpacked,
            last: header & 1 == 1,
        })
    }

    fn compressed(&mut self, content: &[u8]) -> Result<usize> {
        let mut from = Reader::new(content);
        let literals = skip_literals(&mut from)?;
        let sequences = match from.byte(WHAT)? {
            byte @ 0..128 => usize::from(byte),
            byte @ 128..255 => (usize::from(byte - 128) << 8) + usize::from(from.byte(WHAT)?),
            255 => usize::from(u16::from_le_bytes(from.array(WHAT)?)) + 0x7f00,
        };
        if sequences == 0 {
            return within(literals);
        }
        let modes = from.byte(WHAT)?;
        self.literals.update(modes >> 6, &LITERALS, &mut from)?;
        self.offsets.update((modes >> 4) & 3, &OFFSETS, &mut from)?;
        self.matches.update((modes >> 2) & 3, &MATCHES, &mut from)?;
        let mut bits = Backward::new(from.take(from.remaining(), WHAT)?)?;
        self.add_matches(sequences, literals, &mut bits)
    }

    fn add_matches(
        &self,
        sequences: usize,
        literals: usize,
        bits: &mut Backward<'_>,
    ) -> Result<usize> {
        let mut unpacked = within(literals)?;
        let mut literal = self.literals.start(bits)?;
        let mut offset = self.offsets.start(bits)?;
        let mut matched = self.matches.start(bits)?;
        for left in (0..sequences).rev() {
            bits.read(u32::from(offset.symbol))?;
            let (base, extra) = MATCH_LENGTHS
                .get(usize::from(matched.symbol))
                .copied()
                .ok_or(Error::Invalid(WHAT))?;
            unpacked = within(unpacked + base as usize + bits.read(extra)? as usize)?;
            let extra = LITERAL_BITS
                .get(usize::from(literal.symbol))
                .copied()
                .ok_or(Error::Invalid(WHAT))?;
            bits.read(extra)?;
            if left > 0 {
                literal = self.literals.next(literal, bits)?;
                matched = self.matches.next(matched, bits)?;
                offset = self.offsets.next(offset, bits)?;
            }
        }
        Ok(unpacked)
    }
}

fn too_large(size: usize) -> Error {
    Error::TooLarge {
        what: "zstd block",
        got: size as u64,
        limit: MAX_BLOCK as u64,
    }
}

fn within(size: usize) -> Result<usize> {
    if size > MAX_BLOCK {
        Err(too_large(size))
    } else {
        Ok(size)
    }
}

/// Steps over the literals and returns how many bytes they unpack to.
fn skip_literals(from: &mut Reader<'_>) -> Result<usize> {
    let first = from.byte(WHAT)?;
    let kind = first & 3;
    // The size format decides how many more bytes the header has.
    let more = match (kind, (first >> 2) & 3) {
        (0 | 1, 0 | 2) => 0,
        (0 | 1, 1) => 1,
        (0 | 1, _) => 2,
        (_, 0 | 1) => 2,
        (_, 2) => 3,
        (_, _) => 4,
    };
    let mut raw = [0; 8];
    raw[0] = first;
    raw[1..=more].copy_from_slice(from.take(more, WHAT)?);
    let header = u64::from_le_bytes(raw);
    let field = |shift: u32, bits: u32| ((header >> shift) & ((1 << bits) - 1)) as usize;
    let (unpacked, stored) = match (kind, more) {
        (0 | 1, 0) => (field(3, 5), field(3, 5)),
        (0 | 1, 1) => (field(4, 12), field(4, 12)),
        (0 | 1, _) => (field(4, 20), field(4, 20)),
        (_, 2) => (field(4, 10), field(14, 10)),
        (_, 3) => (field(4, 14), field(18, 14)),
        (_, _) => (field(4, 18), field(22, 18)),
    };
    // One byte stands for all of them in a run.
    from.take(if kind == 1 { 1 } else { stored }, WHAT)?;
    Ok(unpacked)
}

/// What the format fixes about one of the three tables.
struct Kind {
    symbols: usize,
    max_accuracy: u32,
    accuracy: u32,
    predefined: &'static [i16],
}

const LITERALS: Kind = Kind {
    symbols: 36,
    max_accuracy: 9,
    accuracy: 6,
    predefined: &[
        4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1,
        1, 1, -1, -1, -1, -1,
    ],
};
const OFFSETS: Kind = Kind {
    symbols: 32,
    max_accuracy: 8,
    accuracy: 5,
    predefined: &[
        1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1,
    ],
};
const MATCHES: Kind = Kind {
    symbols: 53,
    max_accuracy: 9,
    accuracy: 6,
    predefined: &[
        1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1,
    ],
};

/// Extra bits of each literal length code.
const LITERAL_BITS: [u32; 36] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11,
    12, 13, 14, 15, 16,
];

/// Shortest match and extra bits of each match length code.
const MATCH_LENGTHS: [(u32, u32); 53] = {
    let mut codes = [(0, 0); 53];
    let mut code = 0;
    while code < 32 {
        codes[code] = (code as u32 + 3, 0);
        code += 1;
    }
    let extra = [
        1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
    ];
    let mut base = 35;
    while code < 53 {
        // Each code starts where the one before it ends.
        codes[code] = (base, extra[code - 32]);
        base += 1 << extra[code - 32];
        code += 1;
    }
    codes
};

#[derive(Debug, Clone, Copy, Default)]
struct State {
    symbol: u8,
    bits: u8,
    base: u16,
}

/// A finite state entropy decoding table.
#[derive(Debug, Default)]
struct Table {
    accuracy: u32,
    states: Vec<State>,
}

impl Table {
    /// `mode` is the two bits the block has for this table.
    fn update(&mut self, mode: u8, kind: &Kind, from: &mut Reader<'_>) -> Result<()> {
        match mode {
            0 => self.build(kind.accuracy, kind.predefined),
            1 => {
                let symbol = from.byte(WHAT)?;
                if usize::from(symbol) >= kind.symbols {
                    return Err(Error::Invalid(WHAT));
                }
                self.accuracy = 0;
                self.states.clear();
                self.states.push(State {
                    symbol,
                    ..State::default()
                });
                Ok(())
            }
            2 => {
                let (accuracy, shares) = read_shares(kind, from)?;
                self.build(accuracy, &shares)
            }
            _ if self.states.is_empty() => Err(Error::Invalid(WHAT)),
            _ => Ok(()),
        }
    }

    /// `shares` is how many states each symbol has, -1 for one full reset.
    fn build(&mut self, accuracy: u32, shares: &[i16]) -> Result<()> {
        let size = 1_usize << accuracy;
        self.accuracy = accuracy;
        self.states.clear();
        self.states.resize(size, State::default());
        let mut next = [0_u32; 53];
        let mut high = size;
        for (symbol, share) in (0_u8..).zip(shares) {
            next[usize::from(symbol)] = u32::from(share.unsigned_abs());
            if *share < 0 {
                high = high.checked_sub(1).ok_or(Error::Invalid(WHAT))?;
                self.states[high].symbol = symbol;
            }
        }
        let step = (size >> 1) + (size >> 3) + 3;
        let mut at = 0;
        for (symbol, share) in (0_u8..).zip(shares) {
            for _ in 0..*share {
                self.states[at].symbol = symbol;
                loop {
                    at = (at + step) & (size - 1);
                    if at < high || high == 0 {
                        break;
                    }
                }
            }
        }
        for state in &mut self.states {
            let count = &mut next[usize::from(state.symbol)];
            // A share is never 0 for a symbol that was placed above.
            let bits = accuracy.saturating_sub(count.checked_ilog2().unwrap_or(0));
            state.bits = bits as u8;
            state.base = ((*count << bits) as usize).saturating_sub(size) as u16;
            *count += 1;
        }
        Ok(())
    }

    fn start(&self, bits: &mut Backward<'_>) -> Result<State> {
        self.at(bits.read(self.accuracy)?)
    }

    fn next(&self, state: State, bits: &mut Backward<'_>) -> Result<State> {
        self.at(u32::from(state.base) + bits.read(u32::from(state.bits))?)
    }

    fn at(&self, state: u32) -> Result<State> {
        self.states
            .get(state as usize)
            .copied()
            .ok_or(Error::Invalid(WHAT))
    }
}

/// Reads a table description (RFC 8878, 4.1.1).
fn read_shares(kind: &Kind, from: &mut Reader<'_>) -> Result<(u32, Vec<i16>)> {
    let bytes = from.clone().take(from.remaining(), WHAT)?;
    let mut at = 4_usize;
    let accuracy = peek(bytes, 0, 4) + 5;
    if accuracy > kind.max_accuracy {
        return Err(Error::Invalid(WHAT));
    }
    let mut left = 1_i32 << accuracy;
    let mut shares = Vec::with_capacity(kind.symbols);
    while left > 0 {
        let bits = (left + 1).ilog2() + 1;
        let low = (1 << (bits - 1)) - 1;
        let threshold = (1 << bits) - 1 - (left + 1);
        let mut value = peek(bytes, at, bits).cast_signed();
        if value & low < threshold {
            // Small values are written with one bit less.
            value &= low;
            at += bits as usize - 1;
        } else {
            if value > low {
                value -= threshold;
            }
            at += bits as usize;
        }
        let share = value - 1;
        left -= share.abs();
        shares.push(i16::try_from(share).map_err(|_| Error::Invalid(WHAT))?);
        // After a 0, two bits say how many more follow; 3 means "and go on".
        let mut zeros = if share == 0 { 3 } else { 0 };
        while zeros == 3 && shares.len() <= kind.symbols {
            zeros = peek(bytes, at, 2);
            at += 2;
            shares.extend((0..zeros).map(|_| 0));
        }
        if shares.len() > kind.symbols {
            return Err(Error::Invalid(WHAT));
        }
    }
    if left != 0 {
        return Err(Error::Invalid(WHAT));
    }
    from.take(at.div_ceil(8), WHAT)?;
    Ok((accuracy, shares))
}

/// `count` bits, at most 32, from bit `at` upwards; zeros after the end.
#[inline]
fn peek(bytes: &[u8], at: usize, count: u32) -> u32 {
    let rest = bytes.get(at / 8..).unwrap_or_default();
    let word = match rest.first_chunk::<8>() {
        Some(word) => u64::from_le_bytes(*word),
        None => {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            u64::from_le_bytes(word)
        }
    };
    ((word >> (at % 8)) & ((1 << count) - 1)) as u32
}

/// The sequences' bits, which are read from the last one down.
struct Backward<'a> {
    bytes: &'a [u8],
    left: usize,
}

impl<'a> Backward<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self> {
        // The highest set bit of the last byte marks the end.
        let marker = bytes
            .last()
            .and_then(|last| last.checked_ilog2())
            .ok_or(Error::Invalid(WHAT))?;
        Ok(Self {
            bytes,
            left: (bytes.len() - 1) * 8 + marker as usize,
        })
    }

    #[inline]
    fn read(&mut self, count: u32) -> Result<u32> {
        self.left = self
            .left
            .checked_sub(count as usize)
            .ok_or(Error::Truncated(WHAT))?;
        Ok(peek(self.bytes, self.left, count))
    }
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;
