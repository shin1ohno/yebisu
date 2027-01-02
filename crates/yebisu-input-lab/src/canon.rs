//! A hash that does not tell the names of letters apart. The letters `1` to
//! `4` are only names: two states that differ in who is called what have the
//! same future, and a search needs only one of them. Every letter counts as
//! the first, second, ... that comes up as the state is read, in whatever form
//! it is there (`letters.rs`).
use std::hash::{BuildHasherDefault, Hash, Hasher};

use crate::letters::letters;

#[derive(Default)]
struct Canon {
    state: u64,
    /// What each letter counts as, in the order they came up.
    names: Vec<char>,
}

const MIX: u128 = 0x9e37_79b9_7f4a_7c15;

impl Canon {
    fn mix(&mut self, value: u64) {
        let product = u128::from(self.state ^ value).wrapping_add(1) * MIX;
        let bytes = product.to_le_bytes();
        let (low, high) = bytes.split_at(8);
        let word = |half: &[u8]| {
            half.iter()
                .rev()
                .fold(0_u64, |word, byte| word << 8 | u64::from(*byte))
        };
        self.state = word(low) ^ word(high).rotate_left(29);
    }

    fn char(&mut self, char: char) {
        // Which form it has, and then the letters in it.
        let names = letters(char.encode_utf8(&mut [0; 4]));
        let plain = names.chars().eq([char]);
        if plain && !('1'..='4').contains(&char) {
            self.mix(u64::from(u32::from(char)) + 16);
            return;
        }
        self.mix(u64::from(!plain) + 1);
        for name in names.chars() {
            let at = self.names.iter().position(|known| *known == name);
            let at = at.unwrap_or_else(|| {
                self.names.push(name);
                self.names.len() - 1
            });
            self.mix(at as u64 + 4);
        }
    }
}

impl Hasher for Canon {
    fn write(&mut self, bytes: &[u8]) {
        self.mix(bytes.len() as u64);
        match std::str::from_utf8(bytes) {
            Ok(text) => text.chars().for_each(|char| self.char(char)),
            Err(_) => bytes.iter().for_each(|byte| self.mix(u64::from(*byte))),
        }
    }
    /// Only a `char` is hashed as one in these types.
    fn write_u32(&mut self, value: u32) {
        match char::from_u32(value) {
            Some(char) => self.char(char),
            None => self.mix(u64::from(value)),
        }
    }
    fn write_u8(&mut self, value: u8) {
        self.mix(u64::from(value));
    }
    fn write_u16(&mut self, value: u16) {
        self.mix(u64::from(value));
    }
    fn write_u64(&mut self, value: u64) {
        self.mix(value);
    }
    fn write_usize(&mut self, value: usize) {
        self.mix(value as u64);
    }
    fn finish(&self) -> u64 {
        self.state
    }
}

pub fn hash(value: &impl Hash) -> u64 {
    let mut hasher = Canon::default();
    value.hash(&mut hasher);
    // Once more, so that the last value reaches every bit.
    hasher.mix(0x51);
    hasher.finish()
}

/// The keys are hashes already.
#[derive(Default)]
pub struct Same(u64);

impl Hasher for Same {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(*byte);
        }
    }
    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

pub type Seen = std::collections::HashSet<u64, BuildHasherDefault<Same>>;
