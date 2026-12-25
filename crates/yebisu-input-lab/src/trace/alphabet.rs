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
const HANGUL: (u32, u32) = (0xac00, 0xd7a3);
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
            Wanted::Text(Script::Other | Script::Mixed) => (SIGNS, "sign"),
            Wanted::Key(Class::Digit) => (DIGITS, "digit"),
            Wanted::Key(Class::Letter) => (HAN, "letter"),
            Wanted::Key(Class::Accent) => ((0, ACCENTS.len() as u32 - 1), "accent"),
            Wanted::Key(_) => (SIGNS, "sign"),
        };
        let (first, last) = range;
        let made = self.made.entry(first).or_default();
        let mut char = ' ';
        for _ in first..=last {
            let code = first + *made % (last - first + 1);
            *made += 1;
            char = if first == 0 {
                ACCENTS[code as usize]
            } else {
                char::from_u32(code).unwrap_or(' ')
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
