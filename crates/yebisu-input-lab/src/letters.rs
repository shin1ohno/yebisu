//! The specification follows letters by name, `1` to `4`. An input source
//! does not keep them: in `にほんg` the letters before the last are another
//! text than they were in `にほn`, and a Korean syllable is one character.
//! This stands between the two: UIKit's side speaks as an input source does,
//! and what comes back is named again.
use std::ops::Deref;

use yebisu_input::{Answer, Item, Stroke};

use crate::{
    app::{App, Surface},
    machine::{Machine, Out, Quiet, Replaced},
    step::{Step, Tongue},
    uikit::Timing,
};

/// `１`: a letter that the input source converted.
const CONVERTED: u32 = 0xff10;
const HANGUL: u32 = 0xac00;
/// One before `\u{3105}`, the first letter of Zhuyin.
const BOPOMOFO: u32 = 0x3104;
/// Pinyin's marked text has it between syllables, and nothing that UIKit
/// commits (docs/uikit-facts.md F19).
pub const GAP: char = '\u{2006}';
/// The comma that Pinyin types.
pub const COMMA: char = '\u{ff0c}';

fn number(char: char) -> Option<u32> {
    char.to_digit(10).filter(|digit| (1..=4).contains(digit))
}

/// What the input source makes of letters it is done with.
pub fn converted(text: &str) -> String {
    text.chars()
        .map(|char| {
            number(char)
                .and_then(|digit| char::from_u32(CONVERTED + digit))
                .unwrap_or(char)
        })
        .collect()
}

/// `text` without its last letter.
pub fn but_last(text: &str) -> &str {
    let mut chars = text.chars();
    chars.next_back();
    chars.as_str()
}

/// Marked text: the input source converted all but the last letter.
fn marked(text: &str) -> String {
    let before = but_last(text);
    converted(before) + &text[before.len()..]
}

/// Pinyin's marked text: letters as they are, each a syllable of its own.
fn gapped(text: &str) -> String {
    let mut gapped = String::new();
    for char in text.chars() {
        let letter = number(char).is_some();
        if letter
            && gapped
                .chars()
                .next_back()
                .is_some_and(|last| number(last).is_some())
        {
            gapped.push(GAP);
        }
        gapped.push(char);
    }
    gapped
}

/// Zhuyin's marked text: its own letters, until a space or a tone converts them.
fn zhuyin(text: &str) -> String {
    let letter = |char| char::from_u32(BOPOMOFO + number(char)?);
    text.chars()
        .map(|char| letter(char).unwrap_or(char))
        .collect()
}

/// Marked text as the input source shows it, and commits it if it has to.
pub fn shown(tongue: Tongue, text: &str) -> String {
    match tongue {
        Tongue::Japanese => marked(text),
        Tongue::Pinyin => gapped(text),
        Tongue::Zhuyin => zhuyin(text),
    }
}

/// Marked text as the person reads it.
fn read(text: &str) -> String {
    letters(text).replace(GAP, "")
}

/// The consonants that the letters 1 to 4 begin a syllable with, and which of
/// the first consonants of a syllable they are. As its second letter they are
/// the first four vowels.
const FIRST: [(char, u32); 4] = [('ㄱ', 0), ('ㄴ', 2), ('ㄷ', 3), ('ㄹ', 5)];
const VOWELS: u32 = 28;
const FIRSTS: u32 = 588;

/// The page types many letters, each with a name of its own: `KEYS` syllables
/// that no name above makes, and behind them one for each two of these.
const PAGE: u32 = 0xb9c8;
const KEYS: u32 = 80;

fn page_letter(char: char) -> Option<u32> {
    u32::from(char).checked_sub(PAGE).filter(|at| *at < KEYS)
}

/// Two letters of the page as one syllable.
fn page_syllable(letters: &str) -> Option<char> {
    let mut letters = letters.chars().map(page_letter);
    match (letters.next()??, letters.next()??, letters.next()) {
        (first, second, None) => char::from_u32(PAGE + KEYS * (first + 1) + second),
        _ => None,
    }
}

fn page_letters(char: char) -> Option<String> {
    let at = u32::from(char).checked_sub(PAGE + KEYS)?;
    let name = |at| char::from_u32(PAGE + at);
    let two = [name(at / KEYS)?, name(at % KEYS)?];
    (at < KEYS * KEYS).then(|| two.into_iter().collect())
}

/// One syllable of up to two letters.
pub fn syllable(letters: &str) -> String {
    if let Some(syllable) = page_syllable(letters) {
        return syllable.into();
    }
    let mut digits = letters.chars().map(number);
    let first = digits.next().flatten().and_then(|digit| {
        let at = usize::try_from(digit).ok()?.checked_sub(1)?;
        FIRST.get(at)
    });
    let made = match (first, digits.next(), digits.next()) {
        (Some((alone, _)), None, _) => Some(*alone),
        (Some((_, first)), Some(Some(vowel)), None) => {
            char::from_u32(HANGUL + first * FIRSTS + (vowel - 1) * VOWELS)
        }
        _ => None,
    };
    made.map_or_else(|| letters.into(), String::from)
}

/// The letters that made one syllable.
fn typed(char: char) -> Option<String> {
    if let Some(letters) = page_letters(char) {
        return Some(letters);
    }
    let name = |at: usize| {
        u32::try_from(at + 1)
            .ok()
            .and_then(|at| char::from_digit(at, 10))
    };
    if let Some(at) = FIRST.iter().position(|(alone, _)| *alone == char) {
        return Some(name(at)?.into());
    }
    let code = u32::from(char).checked_sub(HANGUL)?;
    let at = FIRST
        .iter()
        .position(|(_, first)| *first == code / FIRSTS)?;
    let vowel = char::from_digit(code % FIRSTS / VOWELS + 1, 10)?;
    Some([name(at)?, vowel].into_iter().collect())
}

/// The letters that made `text`.
pub(crate) fn letters(text: &str) -> String {
    let mut letters = String::new();
    for char in text.chars() {
        let code = u32::from(char);
        if (CONVERTED + 1..=CONVERTED + 4).contains(&code) {
            letters.extend(char::from_digit(code - CONVERTED, 10));
        } else if (BOPOMOFO + 1..=BOPOMOFO + 4).contains(&code) {
            letters.extend(char::from_digit(code - BOPOMOFO, 10));
        } else if let Some(typed) = typed(char) {
            letters += &typed;
        } else {
            letters.push(if char == COMMA { ',' } else { char });
        }
    }
    letters
}

fn named(outs: Vec<Out>) -> Vec<Out> {
    outs.into_iter()
        .map(|out| match out {
            Out::Send(term, Item::Text(text)) => Out::Send(term, Item::Text(letters(&text))),
            // A letter with a modifier of the key band.
            Out::Send(term, Item::Key(mut stroke, phase)) => {
                stroke.key = letters(&stroke.key);
                stroke.text = stroke.text.as_deref().map(letters);
                Out::Send(term, Item::Key(stroke, phase))
            }
            out => out,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Letters<M>(M);

impl<M> Deref for Letters<M> {
    type Target = M;
    fn deref(&self) -> &M {
        &self.0
    }
}

impl<M: Machine> Machine for Letters<M> {
    fn new(app: &App, timing: Timing) -> Self {
        Self(M::new(app, timing))
    }
    fn app_changed(&mut self, app: &App, step: Step) -> Vec<Out> {
        named(self.0.app_changed(app, step))
    }
    fn tap_field(&mut self, app: &App, field: u8) -> Vec<Out> {
        named(self.0.tap_field(app, field))
    }
    fn tap_terminal(&mut self, app: &App) -> Vec<Out> {
        named(self.0.tap_terminal(app))
    }
    fn key_down(&mut self, app: &App, stroke: &Stroke, repeat: bool) -> (Answer, Vec<Out>) {
        let (answer, outs) = self.0.key_down(app, stroke, repeat);
        (answer, named(outs))
    }
    fn key_up(&mut self, app: &App, key: &str) -> Vec<Out> {
        named(self.0.key_up(app, key))
    }
    fn drains(&mut self) -> bool {
        self.0.drains()
    }
    fn tells(&mut self) -> bool {
        self.0.tells()
    }
    fn holds_press(&self, app: &App) -> bool {
        self.0.holds_press(app)
    }
    fn last_word(&self) -> String {
        letters(&self.0.last_word())
    }
    fn composes(&self, app: &App) -> bool {
        self.0.composes(app)
    }
    fn fill(&mut self, app: &App, of: Surface, field: u8, text: &str, selected: bool) -> bool {
        self.0.fill(app, of, field, text, selected)
    }
    fn ime_press(&mut self, app: &App, alt: bool) -> (bool, Vec<Out>) {
        let (first, outs) = self.0.ime_press(app, alt);
        (first, named(outs))
    }
    fn insert(&mut self, app: &App, whole: bool, text: &str) -> Vec<Out> {
        if whole && !text.is_empty() {
            // It reads the text back that it gives.
            let marked = self.0.marked(app);
            return named(self.0.insert(app, true, &marked));
        }
        named(self.0.insert(app, whole, text))
    }
    fn commit(&mut self, app: &App, text: &str) -> Vec<Out> {
        named(self.0.insert(app, false, &converted(text)))
    }
    fn mark(&mut self, app: &App, text: &str) -> Vec<Out> {
        named(self.0.mark(app, &shown(app.tongue, text)))
    }
    fn before_caret(&self, app: &App) -> String {
        read(&self.0.before_caret(app))
    }
    fn accent_waits(&self) -> bool {
        self.0.accent_waits()
    }
    fn waiting(&self) -> String {
        read(&self.0.waiting())
    }
    fn erase(&mut self, app: &App, count: usize) -> Vec<Out> {
        named(self.0.erase(app, count))
    }
    fn band_control(&mut self, app: &App) -> Vec<Out> {
        named(self.0.band_control(app))
    }
    fn band_key(&mut self, app: &App, stroke: &Stroke) -> Vec<Out> {
        named(self.0.band_key(app, stroke))
    }
    fn observe(&mut self, app: &App, responder: bool, keys_down: usize) -> Vec<Out> {
        named(self.0.observe(app, responder, keys_down))
    }
    fn source_changes(&mut self, app: &App) -> Vec<Out> {
        named(self.0.source_changes(app))
    }
    fn quiet(&mut self, app: &App, did: Quiet) -> Vec<Out> {
        named(self.0.quiet(app, did))
    }
    fn told(&mut self, app: &App) -> Vec<Out> {
        named(self.0.told(app))
    }
    fn tap_paste(&mut self, app: &App) -> Vec<Out> {
        named(self.0.tap_paste(app))
    }
    fn paste_done(&mut self, app: &App, ok: bool) -> Vec<Out> {
        named(self.0.paste_done(app, ok))
    }
    fn drawn(&mut self, app: &App) -> Vec<Out> {
        named(self.0.drawn(app))
    }
    fn replaced(&mut self, app: &App, replaced: Replaced) -> Vec<Out> {
        named(self.0.replaced(app, replaced))
    }
    fn accepts(&self, app: &App) -> bool {
        self.0.accepts(app)
    }
    fn reclaims(&self) -> bool {
        self.0.reclaims()
    }
    fn strict(&self) -> bool {
        self.0.strict()
    }
    fn has_band(&self, app: &App) -> bool {
        self.0.has_band(app)
    }
    fn marked(&self, app: &App) -> String {
        read(&self.0.marked(app))
    }
    fn field(&self, surface: Surface, field: u8) -> String {
        letters(&self.0.field(surface, field))
    }
    fn holds(&self) -> String {
        read(&self.0.holds())
    }
    fn handed(&self) -> String {
        letters(&self.0.handed())
    }
    fn describe(&self, app: &App) -> Vec<(&'static str, String)> {
        let words = self.0.describe(app).into_iter();
        words.map(|(name, text)| (name, letters(&text))).collect()
    }
}
