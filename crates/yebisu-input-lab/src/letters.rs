//! The specification follows letters by name, `1` to `4`. An input source
//! does not keep them: in `にほんg` the letters before the last are another
//! text than they were in `にほn`, and a Korean syllable is one character.
//! This stands between the two: UIKit's side speaks as an input source does,
//! and what comes back is named again.
use std::ops::Deref;

use yebisu_input::{Answer, Item, Quiet, Stroke};

use crate::{
    app::{App, Surface},
    machine::{Machine, Out, Replaced},
    step::Step,
    uikit::Timing,
};

/// `１`: a letter that the input source converted.
const CONVERTED: u32 = 0xff10;
const HANGUL: u32 = 0xac00;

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
pub fn marked(text: &str) -> String {
    let before = but_last(text);
    converted(before) + &text[before.len()..]
}

/// One syllable of up to two letters.
pub fn syllable(letters: &str) -> String {
    let code = letters
        .chars()
        .rev()
        .try_fold(0, |code, char| Some(code * 5 + number(char)?));
    code.and_then(|code| char::from_u32(HANGUL + code))
        .map_or_else(|| letters.into(), String::from)
}

/// The letters that made `text`.
fn letters(text: &str) -> String {
    let mut letters = String::new();
    for char in text.chars() {
        let code = u32::from(char);
        if (CONVERTED + 1..=CONVERTED + 4).contains(&code) {
            letters.extend(char::from_digit(code - CONVERTED, 10));
        } else if (HANGUL + 1..HANGUL + 25).contains(&code) {
            let code = code - HANGUL;
            letters.extend(char::from_digit(code % 5, 10));
            letters.extend(
                (code >= 5)
                    .then(|| char::from_digit(code / 5, 10))
                    .flatten(),
            );
        } else {
            letters.push(char);
        }
    }
    letters
}

fn named(outs: Vec<Out>) -> Vec<Out> {
    outs.into_iter()
        .map(|out| match out {
            Out::Send(term, Item::Text(text)) => Out::Send(term, Item::Text(letters(&text))),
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
    fn control_down(&mut self) {
        self.0.control_down();
    }
    fn drains(&mut self) -> bool {
        self.0.drains()
    }
    fn forwarded_press(&mut self, repeat: bool) -> Vec<Out> {
        named(self.0.forwarded_press(repeat))
    }
    fn ime_press(&mut self, app: &App) -> (bool, Vec<Out>) {
        let (first, outs) = self.0.ime_press(app);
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
        named(self.0.mark(app, &marked(text)))
    }
    fn before_caret(&self, app: &App) -> String {
        letters(&self.0.before_caret(app))
    }
    fn waiting(&self) -> String {
        letters(&self.0.waiting())
    }
    fn erase(&mut self, app: &App, count: usize) -> Vec<Out> {
        let text = self.0.before_caret(app);
        let mut found = 0;
        let chars = text
            .chars()
            .rev()
            .take_while(|char| {
                let more = found < count;
                found += letters(&char.to_string()).chars().count();
                more
            })
            .count();
        named(self.0.erase(app, chars))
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
    fn quiet(&mut self, app: &App, did: Quiet) -> Vec<Out> {
        named(self.0.quiet(app, did))
    }
    fn told(&mut self, app: &App) -> Vec<Out> {
        named(self.0.told(app))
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
    fn marked(&self, app: &App) -> String {
        letters(&self.0.marked(app))
    }
    fn field(&self, surface: Surface, field: u8) -> String {
        letters(&self.0.field(surface, field))
    }
    fn holds(&self) -> String {
        letters(&self.0.holds())
    }
    fn describe(&self, app: &App) -> Vec<(&'static str, String)> {
        let words = self.0.describe(app).into_iter();
        words.map(|(name, text)| (name, letters(&text))).collect()
    }
}
