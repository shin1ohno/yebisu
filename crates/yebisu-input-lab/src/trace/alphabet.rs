//! Made-up letters. The core tells no two of one kind apart, so any will do
//! as long as no two that are in use are the same.
use std::collections::HashMap;

use yebisu_input::trace::{
    Wanted,
    word::{Class, Script},
};

/// First and last character of each kind. Except for syllables and digits
/// they need not be of the script they stand for.
const HAN: (u32, u32) = (0x4e00, 0x9fff);
/// Syllables of five jamo each, so that none is the beginning of another: the
/// core compares them by their jamo. By number, not by character.
const HANGUL: (u32, u32) = (1, 19 * 7 * 11);
/// The vowels and the last consonants of two jamo.
const VOWELS: [u32; 7] = [9, 10, 11, 14, 15, 16, 19];
const LASTS: [u32; 11] = [3, 5, 6, 9, 10, 11, 12, 13, 14, 15, 18];
const DIGITS: (u32, u32) = (0x30, 0x39);
/// Signs without a word in them.
const SIGNS: (u32, u32) = (0x2190, 0x23ff);
/// Two UTF-16 units each.
const PAIRS: (u32, u32) = (0x20000, 0x2a6df);
const CONTROLS: (u32, u32) = (0x80, 0x9f);
/// What `Stroke::may_be_dead` takes for an accent on every layout.
const ACCENTS: &[char] = &[
    '\'', '"', '^', '`', '~', '\u{a8}', '\u{af}', '\u{b4}', '\u{b8}', '\u{2c6}', '\u{2c7}',
];
/// The letters that the core knows the accent of, with Option. By number.
const NAMED: (u32, [char; 4]) = (1 << 21, ['e', 'u', 'i', 'n']);

#[derive(Clone, Debug, Default)]
pub struct Alphabet {
    /// How many were made of each kind, by its first character.
    made: HashMap<u32, u32>,
    names: HashMap<char, String>,
    count: usize,
}

impl Alphabet {
    /// A character that is not in `used`, if its kind has one left.
    pub fn make(&mut self, wanted: Wanted, used: &str) -> char {
        let (range, name) = match wanted {
            Wanted::Text(Script::Latin) => (HAN, "latin"),
            Wanted::Text(Script::Kana) => (HAN, "kana"),
            Wanted::Text(Script::Han) => (HAN, "han"),
            Wanted::Text(Script::Hangul) => (HANGUL, "hangul"),
            Wanted::Text(Script::Digit) => (DIGITS, "digit"),
            Wanted::Text(Script::Pair) => (PAIRS, "pair"),
            Wanted::Text(Script::Control) => (CONTROLS, "control"),
            Wanted::Text(Script::Other | Script::Mixed | Script::Gap) => (SIGNS, "sign"),
            Wanted::Key(Class::Digit) => (DIGITS, "digit"),
            Wanted::Key(Class::Letter | Class::Silent) => (HAN, "letter"),
            Wanted::Key(Class::Accent) => ((0, ACCENTS.len() as u32 - 1), "accent"),
            Wanted::Key(Class::DeadLetter) => {
                let last = NAMED.0 + NAMED.1.len() as u32 - 1;
                ((NAMED.0, last), "accent-key")
            }
            Wanted::Key(_) => (SIGNS, "sign"),
        };
        let (first, last) = range;
        let made = self.made.entry(first).or_default();
        let mut char = ' ';
        for _ in first..=last {
            let code = first + *made % (last - first + 1);
            *made += 1;
            char = match first {
                0 => ACCENTS[code as usize],
                1 => syllable(code - 1),
                first if first == NAMED.0 => NAMED.1[(code - first) as usize],
                _ => char::from_u32(code).unwrap_or(' '),
            };
            if !used.contains(char) {
                break;
            }
        }
        self.count += 1;
        self.names.insert(char, format!("{name}{}", self.count));
        char
    }

    /// What a report calls `char`.
    pub fn name(&self, char: char) -> String {
        let known = self.names.get(&char).cloned();
        known.unwrap_or_else(|| char.escape_debug().to_string())
    }
}

fn syllable(number: u32) -> char {
    let vowel = VOWELS[(number / 11 % 7) as usize];
    let last = LASTS[(number % 11) as usize];
    let code = 0xac00 + number / 77 * 588 + vowel * 28 + last;
    char::from_u32(code).unwrap_or(' ')
}
