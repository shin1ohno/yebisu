//! Text as search compares it. A query and the text it looks for go through
//! the same function, so they meet however the screen spelled, spaced, wrapped
//! or framed the words.
//!
//! What happens, in this order: NFKC, case folding, then every blank, control,
//! invisible, box-drawing, block, braille and bullet character is dropped, and
//! the signs `>` and `|` with them. They quote and frame text, but they
//! also redirect and pipe it, and a program that wraps a command may put them
//! at the edge of a row, where nothing tells one use from the other. A person
//! types the command on one line; so the signs count nowhere, and
//! [`signs_agree`] tells afterwards which hits have them as typed.
//!
//! The rules look at one character only, so
//!
//! - lines can be folded one by one: `fold(a) + fold(b) == fold(a + "\n" + b)`;
//! - folding twice changes nothing;
//! - a piece cut out of a line folds to a piece of the folded line, unless the
//!   cut separates a mark from its letter.

use icu_normalizer::{
    ComposingNormalizerBorrowed,
    properties::{CanonicalCombiningClassMapBorrowed, CanonicalDecompositionBorrowed, Decomposed},
};
use std::ops::Range;

/// Marks after one letter that are looked at together. Hostile output can
/// stack any number; the rest starts a new cluster and is dropped.
const MAX_CLUSTER: usize = 32;

/// Folded text, and where each byte of it came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Normal {
    pub text: String,
    /// For each byte of `text`, the bytes of the original it stands for.
    pub back: Vec<(u32, u32)>,
}

impl Normal {
    /// The stretch of the original that a match in `text` covers.
    pub fn source(&self, found: Range<usize>) -> Option<Range<usize>> {
        let last = found
            .end
            .checked_sub(1)
            .filter(|last| *last >= found.start)?;
        let (from, _) = *self.back.get(found.start)?;
        let (_, to) = *self.back.get(last)?;
        Some(from as usize..to as usize)
    }
}

/// Folds `text` and remembers where every byte came from.
pub fn normalize(text: &str) -> Normal {
    let mut normal = Normal::default();
    run(text, false, &mut normal);
    normal
}

/// The same text as [`normalize`], appended to `out`, without the way back.
pub fn fold(text: &str, out: &mut String) {
    run(text, false, out);
}

/// Whether `text`, where `query` was found, also has the signs `>` and `|`
/// where the query has them. Folding drops both, so `a|b` finds `a b` too;
/// lines that agree belong above those that do not. In a frame or a quotation
/// drawn with them the answer can be no although the words are there.
pub fn signs_agree(text: &str, query: &str) -> bool {
    let signed = |text: &str| {
        let mut out = String::with_capacity(text.len());
        run(text, true, &mut out);
        out
    };
    let query = signed(query);
    !query.contains(is_sign) || signed(text).contains(&query)
}

/// Where folded characters go.
trait Sink {
    fn push(&mut self, c: char, source: Range<usize>);
}

impl Sink for String {
    fn push(&mut self, c: char, _: Range<usize>) {
        self.push(c);
    }
}

impl Sink for Normal {
    fn push(&mut self, c: char, source: Range<usize>) {
        let at = |position: usize| u32::try_from(position).unwrap_or(u32::MAX);
        self.text.push(c);
        let span = (at(source.start), at(source.end));
        self.back.resize(self.text.len(), span);
    }
}

/// `signs` keeps `>` and `|`.
fn run(text: &str, signs: bool, out: &mut impl Sink) {
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let end = at + c.len_utf8();
        let Some(simple) = simple(c) else {
            at = cluster(text, at, signs, out);
            continue;
        };
        // A mark behind the letter may change it.
        let next = text.as_bytes().get(end).copied().unwrap_or(b' ');
        if !next.is_ascii()
            && !c.is_ascii_whitespace()
            && text[end..].chars().next().is_some_and(extends)
        {
            at = cluster(text, at, signs, out);
            continue;
        }
        if let Some(c) = simple.filter(|c| signs || !is_sign(*c)) {
            out.push(c, at..end);
        }
        at = end;
    }
}

fn is_sign(c: char) -> bool {
    matches!(c, '>' | '|')
}

/// The folded form of characters that need no tables: `Some(None)` is
/// dropped, `None` needs the slow way.
fn simple(c: char) -> Option<Option<char>> {
    match c {
        '\0'..=' ' | '\u{7f}' => Some(None),
        '!'..='~' => Some(Some(c.to_ascii_lowercase())),
        _ if is_decoration(c) => Some(None),
        // Punctuation, kana and ideographs that fold to themselves. Letters of
        // the Korean keyboard stay too: NFKC would glue them into syllables.
        '\u{3001}'..='\u{3029}'
        | '\u{3041}'..='\u{3096}'
        | '\u{30a1}'..='\u{30fe}'
        | '\u{3131}'..='\u{318e}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}' => Some(Some(c)),
        // Full-width ASCII.
        '\u{ff01}'..='\u{ff5e}' => {
            char::from_u32(u32::from(c) - 0xfee0).map(|c| Some(c.to_ascii_lowercase()))
        }
        _ => None,
    }
}

/// Folds the character at `at` with the marks behind it; returns where the
/// next one starts.
fn cluster(text: &str, at: usize, signs: bool, out: &mut impl Sink) -> usize {
    let mut chars = text[at..].char_indices();
    let Some((_, first)) = chars.next() else {
        return text.len();
    };
    let mut end = at + first.len_utf8();
    let mut source = [first; MAX_CLUSTER];
    let mut len = 1;
    for (offset, c) in chars {
        if len == MAX_CLUSTER || !extends(c) {
            break;
        }
        source[len] = c;
        len += 1;
        end = at + offset + c.len_utf8();
    }
    // A mark whose letter is not here, or was dropped, says nothing.
    if extends(first) {
        return end;
    }
    let mut folded: String = source[..len].iter().copied().map(plain).collect();
    // Folding can take a character apart and composing can make a capital;
    // three rounds settle every character (tested over all of Unicode).
    let nfkc = ComposingNormalizerBorrowed::new_nfkc();
    for _ in 0..3 {
        let mut next = String::with_capacity(folded.len());
        for c in nfkc.normalize_iter(folded.chars()) {
            fold_case(c, &mut next);
        }
        if next == folded {
            break;
        }
        folded = next;
    }
    let mut based = false;
    for c in folded.chars().take(MAX_CLUSTER) {
        if extends(c) && !based {
            continue;
        }
        based = !is_decoration(c)
            && !c.is_whitespace()
            && !c.is_control()
            && (signs || !is_sign(c));
        if based {
            out.push(c, at..end);
        }
    }
    end
}

/// Spacing marks as the combining ones they stand for: a terminal gives
/// `ﾊﾞ` two cells, and some fonts write `は゛`.
fn plain(c: char) -> char {
    match c {
        '\u{309b}' | '\u{ff9e}' => '\u{3099}',
        '\u{309c}' | '\u{ff9f}' => '\u{309a}',
        c => c,
    }
}

/// Full case folding, near enough: by way of capitals, so that `ς` meets `σ`
/// and `ß` meets `SS`.
fn fold_case(c: char, out: &mut String) {
    // Marks stay marks: the capital of U+0345 is a letter.
    if CanonicalCombiningClassMapBorrowed::new().get_u8(c) != 0 {
        out.push(c);
    } else {
        c.to_uppercase()
            .for_each(|upper| out.extend(upper.to_lowercase()));
    }
}

/// Whether `c` belongs to the character before it: combining marks, and the
/// vowels and finals that NFKC composes with what stands before them.
fn extends(c: char) -> bool {
    match c {
        // Where no mark lives, for speed.
        '\0'..='\u{2ff}'
        | '\u{3041}'..='\u{3096}'
        | '\u{30a1}'..='\u{a66e}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{fe30}'..='\u{ff9d}' => false,
        _ => slow_extends(plain(c)),
    }
}

fn slow_extends(c: char) -> bool {
    let classes = CanonicalCombiningClassMapBorrowed::new();
    let mut c = c;
    // Decompositions are at most a few steps deep.
    for _ in 0..8 {
        if classes.get_u8(c) != 0 || composes_as_second(c) {
            return true;
        }
        match CanonicalDecompositionBorrowed::new().decompose(c) {
            Decomposed::Default => return false,
            Decomposed::Singleton(first) | Decomposed::Expansion(first, _) => c = first,
        }
    }
    false
}

/// Characters of combining class 0 that a canonical composition ends with
/// (checked against the tables by a test).
fn composes_as_second(c: char) -> bool {
    matches!(
        c,
        '\u{09be}' | '\u{09d7}' | '\u{0b3e}' | '\u{0b56}' | '\u{0b57}' | '\u{0bbe}' | '\u{0bd7}'
        | '\u{0cc2}' | '\u{0cd5}' | '\u{0cd6}' | '\u{0d3e}' | '\u{0d57}' | '\u{0dcf}' | '\u{0ddf}'
        | '\u{102e}' | '\u{1161}'..='\u{1175}' | '\u{11a8}'..='\u{11c2}' | '\u{1b35}'
        | '\u{11127}' | '\u{1133e}' | '\u{11357}' | '\u{113b8}' | '\u{113bb}' | '\u{113c2}'
        | '\u{113c9}' | '\u{114b0}' | '\u{114ba}' | '\u{114bd}' | '\u{115af}' | '\u{11930}'
        | '\u{1611e}'..='\u{16120}' | '\u{16129}' | '\u{16d67}'
    )
}

/// Characters that carry no words: what frames, fills, spins and points.
fn is_decoration(c: char) -> bool {
    matches!(c,
        // Invisible: joiners, direction marks, variation selectors, fillers.
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}'
        // Boxes, blocks, shapes, braille; scan lines and brackets of old terminals.
        | '\u{2500}'..='\u{25ff}' | '\u{2800}'..='\u{28ff}' | '\u{23af}' | '\u{23b8}'..='\u{23cc}'
        | '\u{1fb00}'..='\u{1fbef}'
        // Bullets, prompts and pointers.
        | '\u{b7}' | '\u{2022}' | '\u{2023}' | '\u{2043}' | '\u{2219}' | '\u{2039}' | '\u{203a}'
        | '\u{276c}'..='\u{2771}' | '\u{279c}' | '\u{27a4}' | '\u{23f4}'..='\u{23fa}'
        // Asterisks that spin.
        | '\u{2722}'..='\u{2727}' | '\u{2729}'..='\u{274b}'
        // Icons of patched fonts, in the private use area.
        | '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{10ffff}')
}

#[cfg(test)]
#[path = "normal_tests.rs"]
mod tests;
