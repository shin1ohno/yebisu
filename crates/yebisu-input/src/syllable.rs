//! Korean. UIKit never marks it: it inserts a syllable, and with the next key
//! takes it back and inserts a longer one, or two (docs/uikit-facts.md F23).
//! It reads the word it works on from the document, and a Delete can reach
//! back into the syllable before (F50). A terminal has no document, so the
//! core keeps the word: the program is given each syllable once the next one
//! begins, and the last one waits here, shown like marked text. What UIKit
//! changes in the part that was given is mended with Delete keys. In a field
//! nothing waits: UIKit edits the field's own text.
use std::ops::Range;

use crate::{
    core::{Coming, Core, Out},
    document::Document,
    effect::{Effect, Item, Keymap},
    key::{Mods, Stroke},
    world::{Arrival, Place},
};

/// Jamo and syllables, the ones a keyboard types.
fn is_hangul(char: char) -> bool {
    matches!(char, '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{a960}'..='\u{a97f}'
        | '\u{ac00}'..='\u{d7ff}')
}

/// The syllables of a word that are kept to read back.
pub(crate) const WORD: usize = 32;

/// The bytes that `one` and `other` begin with alike.
fn common(one: &str, other: &str) -> usize {
    one.chars()
        .zip(other.chars())
        .take_while(|(one, other)| one == other)
        .map(|(char, _)| char.len_utf8())
        .sum()
}

pub(crate) fn ends_in_syllable(text: &str) -> bool {
    text.chars().next_back().is_some_and(is_hangul)
}

/// Whether Zhuyin is being composed: it marks its own letters.
pub(crate) fn is_zhuyin(text: &str) -> bool {
    text.chars()
        .any(|char| matches!(char, '\u{3105}'..='\u{312f}' | '\u{31a0}'..='\u{31bf}'))
}

impl<T: Clone + PartialEq> Core<T> {
    /// A Korean word is being typed at the terminal. UIKit knows it as plain
    /// text.
    pub fn has_open_word(&self) -> bool {
        matches!(self.front, Place::Terminal(_))
            && self.scratch.marked().is_none()
            && !(self.scratch.is_empty() && self.given.is_empty())
    }

    /// What is typed at the terminal and the program does not have: the
    /// composition to draw at its cursor, and how many UTF-16 units of
    /// `document` come before it.
    pub fn waiting(&self) -> (&str, usize) {
        if self.front != self.place || !matches!(self.front, Place::Terminal(_)) {
            return ("", 0);
        }
        let text = self.scratch.text();
        let same = common(&self.given, text);
        (&text[same..], text[..same].encode_utf16().count())
    }

    /// The part of an open word that the program does not have.
    pub(crate) fn untold_word(&self) -> &str {
        if self.has_open_word() {
            let text = self.scratch.text();
            &text[common(&self.given, text)..]
        } else {
            ""
        }
    }

    /// The word is over: the program gets all of it.
    pub(crate) fn give_word<C>(&mut self, out: &mut Out<T, C>) {
        let word = std::mem::take(&mut self.scratch);
        self.give(word.text(), out);
        self.given.clear();
    }

    /// The program gets what makes its part of the word into `target`.
    fn give<C>(&mut self, target: &str, out: &mut Out<T, C>) {
        let Place::Terminal(to) = self.front.clone() else {
            return;
        };
        let same = common(&self.given, target);
        for _ in 0..self.given[same..].chars().count() {
            let delete = Stroke::new("backspace", Mods::NONE);
            self.tap_terminal(to.clone(), &delete, Mods::NONE, out);
        }
        if target.len() > same {
            self.send(to, Item::Text(target[same..].into()), true, out);
        }
        self.given = target.into();
    }

    /// UIKit took back what the program has and put nothing in its place yet.
    pub(crate) fn owes_deletes(&self) -> bool {
        self.has_open_word() && common(&self.given, self.scratch.text()) < self.given.len()
    }

    /// It did not in the same turn: the program is to delete it.
    pub(crate) fn give_deletes<C>(&mut self, out: &mut Out<T, C>) {
        if self.owes_deletes() {
            let same = common(&self.given, self.scratch.text());
            let target = self.given[..same].to_owned();
            self.give(&target, out);
        }
    }

    /// The core changed a field's text or caret itself, or ended the word at
    /// the terminal: UIKit must not go on with a syllable that is not where
    /// it was.
    pub(crate) fn edited(&mut self) {
        self.stale |= self.syllable;
    }

    /// UIKit edits the word, or starts one.
    pub(crate) fn edit_word<C>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        out: &mut Out<T, C>,
    ) {
        if !self.has_open_word() && self.front == self.place {
            out.push(Effect::EndSelection);
        }
        let range = range.filter(|range| range.end <= self.scratch.len());
        self.scratch.insert(range, text);
        if text.is_empty() {
            // UIKit deletes to insert something else, or the next key says
            // what the program is to have.
            return;
        }
        let word = self.scratch.text().to_owned();
        if word == self.given {
            // It inserts again what it took back, to go on behind it.
        } else if ends_in_syllable(&word) {
            let last = word.chars().next_back().map_or(0, char::len_utf8);
            self.give(&word[..word.len() - last], out);
            self.forget_front();
        } else {
            self.give(&word, out);
            self.given.clear();
            self.scratch = Document::default();
        }
    }

    /// How many syllables of a word stay to read back, and about how many
    /// texts on their way are counted. A search that is to come to an end takes
    /// few.
    pub fn keep_syllables(&mut self, word: usize) {
        self.word = word.max(2);
    }

    /// Text without a space can go on for ever. UIKit does not miss what is
    /// forgotten at the front (F49).
    fn forget_front(&mut self) {
        let chars = self.given.chars().count();
        if chars > self.word
            && let Some((at, _)) = self.given.char_indices().nth(chars - self.word / 2)
        {
            let rest = self.scratch.text()[at..].to_owned();
            self.scratch.set_text(&rest);
            self.given = self.given[at..].into();
        }
    }

    /// Whether UIKit is to have this Delete: it takes a syllable apart, or a
    /// composition that has only begun. `pressed`: on a keyboard.
    pub(crate) fn takes_syllable_apart(&self, stroke: &Stroke, pressed: bool) -> bool {
        if stroke.key != "backspace" || !stroke.mods.is_empty() || !self.native.responder {
            return false;
        }
        // The same for a letter that UIKit still has: its own queue keeps the
        // order.
        let coming = self.world.options.arrival == Arrival::AnyTime
            && self.late.is_empty()
            && pressed
            && self.awaits_text();
        if coming || !self.untold_word().is_empty() {
            return true;
        }
        // Any other text of a field is the core's to delete.
        self.syllable
            && matches!(self.front, Place::Field(_))
            && !self.is_marked()
            && ends_in_syllable(self.before_caret())
    }

    /// The text at the front before its caret; none with a selection.
    fn before_caret(&self) -> &str {
        self.document()
            .filter(|document| document.selected().is_empty())
            .map_or("", |document| {
                &document.text()[..document.byte(document.selected().start)]
            })
    }

    /// UIKit has a press whose text did not come yet.
    pub(crate) fn awaits_text(&self) -> bool {
        self.coming
            .iter()
            .any(|one| matches!(one, Coming::Text | Coming::Hidden))
    }

    /// The same as a key goes down, or a letter is down that UIKit repeats.
    pub(crate) fn awaits_letters(&self) -> bool {
        self.awaits_text() || self.letters_down() > 1
    }

    pub(crate) fn awaits_delete(&self) -> bool {
        self.coming.contains(&Coming::Delete)
    }

    /// A Delete waits for UIKit, which finds nothing to delete and tells
    /// nobody.
    pub(crate) fn has_idle_delete(&self) -> bool {
        let selected = self
            .document()
            .is_some_and(|one| !one.selected().is_empty());
        self.awaits_delete()
            && !self.coming.contains(&Coming::Text)
            && self.before_caret().is_empty()
            && !selected
    }

    /// UIKit did what a Delete asked for if that is the oldest press. A Korean
    /// letter takes text back as well.
    pub(crate) fn pop_delete(&mut self) {
        while self
            .coming
            .pop_front_if(|one| *one == Coming::Hidden)
            .is_some()
        {}
        self.coming.pop_front_if(|one| *one == Coming::Delete);
    }

    /// UIKit has a press that types. The word before it does not come again.
    pub(crate) fn awaits_one_more(&mut self) {
        self.same = 0;
        self.done.clear();
        let text = |one: &Coming<T>| *one == Coming::Text;
        if self.coming.iter().filter(|one| text(one)).count() > self.word + 1
            && let Some(oldest) = self.coming.iter().position(text)
        {
            // Nobody hears of a Space that UIKit loses (F86). With more on
            // their way than there can be, the oldest was one.
            self.coming.remove(oldest);
        }
        self.coming.push_back(Coming::Text);
    }

    /// UIKit took text back, or gave a Delete back that found nothing. Only in
    /// Korean a letter does so as well.
    pub(crate) fn took_back(&mut self) {
        if self.syllable && !self.is_marked() {
            self.pop_delete();
        } else {
            self.pop_to_delete();
        }
    }

    /// A Delete did what it can. UIKit works in order: what it was given before
    /// that has come, or never will (F86).
    pub(crate) fn pop_to_delete(&mut self) {
        let delete = self.coming.iter().position(|one| *one == Coming::Delete);
        self.coming.drain(..delete.map_or(0, |at| at + 1));
    }

    /// The text of the oldest press came.
    pub(crate) fn pop_text(&mut self) {
        let came = self.coming.pop_front_if(|one| *one != Coming::Delete);
        // What a key began is typed by keys: UIKit marks it again to convert or
        // to accept it, and goes on with the rest of it. And nobody types on
        // the glass while a key is down or waits.
        let goes_on = self.typed && (self.is_marked() || !self.rest.is_empty());
        self.typed = came.is_some() || goes_on || self.letters_down() > 0 || !self.late.is_empty();
    }

    /// Text comes that was typed after these, or UIKit has nothing left, so
    /// they found nothing to delete. The front still gets them.
    pub(crate) fn idle_deletes<M: Keymap>(&mut self, keys: &mut M, out: &mut Out<T, M::Command>) {
        while self
            .coming
            .pop_front_if(|one| *one == Coming::Delete)
            .is_some()
        {
            let delete = Stroke::new("backspace", Mods::NONE);
            if self.front == self.place {
                self.press(delete, Mods::NONE, false, false, keys, out);
            } else {
                self.press_elsewhere(self.front.clone(), &delete, Mods::NONE, keys, out);
            }
        }
    }

    /// One key can take text back in several calls and insert it in several,
    /// what was there before in front of what is new. Whether `text` is only
    /// what was there: it is not the text of a press.
    pub(crate) fn follows_delete<M: Keymap>(
        &mut self,
        range: Option<&Range<usize>>,
        text: &str,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> bool {
        if text.is_empty() {
            let erased = range.zip(self.document()).map(|(range, document)| {
                let bytes = document.byte(range.start)..document.byte(range.end);
                jamo(document.text().get(bytes).unwrap_or_default())
            });
            self.took.insert_str(0, &erased.unwrap_or_default());
            self.took_back();
            return false;
        }
        let took = std::mem::take(&mut self.took);
        if let Some(rest) = took.strip_prefix(jamo(text).as_str())
            && !rest.is_empty()
        {
            self.took = rest.into();
            return true;
        }
        self.idle_deletes(keys, out);
        false
    }
}

/// The keys a Korean word was typed with, as jamo on their own.
pub(crate) fn jamo(text: &str) -> String {
    const FIRST: &str = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
    const MIDDLE: [&str; 21] = [
        "ㅏ", "ㅐ", "ㅑ", "ㅒ", "ㅓ", "ㅔ", "ㅕ", "ㅖ", "ㅗ", "ㅗㅏ", "ㅗㅐ", "ㅗㅣ", "ㅛ", "ㅜ",
        "ㅜㅓ", "ㅜㅔ", "ㅜㅣ", "ㅠ", "ㅡ", "ㅡㅣ", "ㅣ",
    ];
    const LAST: [&str; 28] = [
        "", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ",
        "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ",
        "ㅎ",
    ];
    let mut keys = String::new();
    for char in text.chars() {
        let code = match char {
            '\u{ac00}'..='\u{d7a3}' => u32::from(char) - 0xac00,
            _ => {
                keys.push(char);
                continue;
            }
        } as usize;
        keys.extend(FIRST.chars().nth(code / 588));
        keys.extend(MIDDLE.get(code % 588 / 28).copied());
        keys.extend(LAST.get(code % 28).copied());
    }
    keys
}
