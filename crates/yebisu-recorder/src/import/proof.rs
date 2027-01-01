//! What a file was, as far as it was read, in a few numbers: enough to go on
//! from there, and to notice that the file is another one now. The numbers are
//! stored, so none of them can be turned back into what the file says.

use ring::digest;
use serde::{Deserialize, Serialize};

/// Bytes at the start, and before the offset, that are always compared.
const PROOF: usize = 1024;
/// Bytes with a sum of their own. All sums are compared when a file may have
/// been edited in its middle.
pub(super) const BLOCK: u64 = 1 << 20;

/// How far a file was read, and what it was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Position {
    /// The next byte to read, of the content without compression.
    pub offset: u64,
    pub head: Proof,
    pub tail: Proof,
    /// The whole blocks before the offset, and what is read of the next one.
    blocks: Vec<u64>,
    part: u64,
}

impl Position {
    /// Where the block begins that the offset is in: it has to be read again to
    /// go on.
    pub(super) fn block(&self) -> u64 {
        self.offset - self.offset % BLOCK
    }
}

/// The length and the digest of a few bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Proof(pub u64, u64);

impl Proof {
    fn of(bytes: &[u8]) -> Self {
        Self(bytes.len() as u64, digest(bytes))
    }
}

/// Enough of an identity to know it again, and nothing of its text.
pub(super) fn digest(bytes: &[u8]) -> u64 {
    let digest = digest::digest(&digest::SHA256, bytes);
    let first = digest.as_ref().iter().take(8);
    first.fold(0, |sum, byte| sum << 8 | u64::from(*byte))
}

/// A sum that goes on where it stopped, in whatever pieces the bytes come. It
/// is for edits, not for forgery, and costs little beside reading.
#[derive(Debug, Clone, Copy, Default)]
struct Sum {
    state: u64,
    /// Bytes that do not fill a word yet, and how many.
    word: u64,
    have: u8,
}

impl Sum {
    fn add(&mut self, bytes: &[u8]) {
        let missing = if self.have == 0 {
            0
        } else {
            8_u8.saturating_sub(self.have)
        };
        let (first, rest) = bytes.split_at(usize::from(missing).min(bytes.len()));
        let (words, last) = rest.as_chunks::<8>();
        first.iter().for_each(|byte| self.byte(*byte));
        for word in words {
            self.mix(u64::from_be_bytes(*word));
        }
        last.iter().for_each(|byte| self.byte(*byte));
    }

    fn byte(&mut self, byte: u8) {
        self.word = self.word << 8 | u64::from(byte);
        self.have += 1;
        if self.have >= 8 {
            self.mix(self.word);
            (self.word, self.have) = (0, 0);
        }
    }

    fn mix(&mut self, word: u64) {
        let mixed = (self.state ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.state = mixed ^ (mixed >> 32);
    }

    /// The sum itself is easily turned back into a short text.
    fn sealed(&self) -> u64 {
        digest(format!("{} {} {}", self.state, self.word, self.have).as_bytes())
    }
}

/// The position of a reader, while the bytes pass.
#[derive(Debug, Clone, Default)]
pub(super) struct Trace {
    pub offset: u64,
    head: Vec<u8>,
    tail: Vec<u8>,
    blocks: Vec<u64>,
    part: Sum,
}

impl Trace {
    /// Begins at an offset, and knows nothing of what stands before it.
    pub(super) fn at(offset: u64) -> Self {
        Self {
            offset,
            ..Self::default()
        }
    }

    /// Goes on from a position whose head, tail and last block were read again.
    pub(super) fn from(position: &Position, head: Vec<u8>, tail: Vec<u8>, block: &[u8]) -> Self {
        let mut part = Sum::default();
        part.add(block);
        Self {
            offset: position.offset,
            head,
            tail,
            blocks: position.blocks.clone(),
            part,
        }
    }

    pub(super) fn pass(&mut self, bytes: &[u8]) {
        let room = PROOF.saturating_sub(self.head.len());
        self.head.extend_from_slice(&bytes[..room.min(bytes.len())]);
        if let Some(last) = bytes.len().checked_sub(PROOF) {
            self.tail.clear();
            self.tail.extend_from_slice(&bytes[last..]);
        } else {
            let extra = (self.tail.len() + bytes.len()).saturating_sub(PROOF);
            self.tail.drain(..extra);
            self.tail.extend_from_slice(bytes);
        }
        let mut rest = bytes;
        while !rest.is_empty() {
            let room = BLOCK - self.offset % BLOCK;
            let (now, later) = rest.split_at(rest.len().min(room as usize));
            self.part.add(now);
            self.offset += now.len() as u64;
            if self.offset.is_multiple_of(BLOCK) {
                self.blocks.push(std::mem::take(&mut self.part).sealed());
            }
            rest = later;
        }
    }

    pub(super) fn position(&self) -> Position {
        Position {
            offset: self.offset,
            head: Proof::of(&self.head),
            tail: Proof::of(&self.tail),
            blocks: self.blocks.clone(),
            part: self.part.sealed(),
        }
    }

    /// Whether what was passed is what stood before `position`.
    pub(super) fn is_at(&self, position: &Position) -> bool {
        position.offset == 0 || self.position() == *position
    }
}

#[cfg(test)]
#[path = "proof_tests.rs"]
mod tests;
