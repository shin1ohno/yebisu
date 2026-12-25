//! Korean. UIKit never marks it: it inserts a syllable, and with the next key
//! takes it back and inserts a longer one, or two (docs/uikit-facts.md F14).
//! It reads the word it works on from the document, and a Delete can reach
//! back into the syllable before (F50). A terminal has no document, so the
//! core keeps the word: the program is given each syllable once the next one
//! begins, and the last one waits here, shown like marked text. What UIKit
//! changes in the part that was given is mended with Delete keys. In a field
//! nothing waits: UIKit edits the field's own text.
use std::ops::Range;

use crate::{
    core::{Core, Out},
    document::Document,
    effect::{Effect, FieldEvent, Item, Keymap, Phase},
    key::{Mods, Stroke},
    world::{Arrival, Place, Slot},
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

impl<T: Clone + PartialEq> Core<T> {
    /// A Korean word is being typed at the terminal. UIKit knows it as plain
    /// text.
    pub fn has_open_word(&self) -> bool {
        matches!(self.place, Place::Terminal(_))
            && self.terminal.marked().is_none()
            && !(self.terminal.is_empty() && self.given.is_empty())
    }

    /// What is typed at the terminal and the program does not have: the
    /// composition to draw at its cursor, and how many UTF-16 units of
    /// `document` come before it.
    pub fn waiting(&self) -> (&str, usize) {
        let text = self.terminal.text();
        let same = common(&self.given, text);
        (&text[same..], text[..same].encode_utf16().count())
    }

    /// The program gets what makes its part of the word into `target`.
    fn give<C>(&mut self, target: &str, out: &mut Out<T, C>) {
        let Place::Terminal(to) = self.place.clone() else {
            return;
        };
        let same = common(&self.given, target);
        for _ in 0..self.given[same..].chars().count() {
            let delete = Stroke::new("backspace", Mods::NONE);
            self.send(to.clone(), Item::Key(delete, Phase::Press), true, out);
        }
        if target.len() > same {
            self.send(to, Item::Text(target[same..].into()), true, out);
        }
        self.given = target.into();
    }

    /// UIKit took back what the program has and put nothing in its place yet.
    pub(crate) fn owes_deletes(&self) -> bool {
        self.has_open_word() && common(&self.given, self.terminal.text()) < self.given.len()
    }

    /// It did not in the same turn: the program is to delete it.
    pub(crate) fn give_deletes<C>(&mut self, out: &mut Out<T, C>) {
        if self.owes_deletes() {
            let same = common(&self.given, self.terminal.text());
            let target = self.given[..same].to_owned();
            self.give(&target, out);
        }
    }

    /// Takes the word away from the terminal shown until now. `None` when the
    /// program has all of it.
    pub(crate) fn lift_word(&mut self, to: &Slot<T>, text: &str) -> Option<String> {
        self.edited_syllable();
        let given = std::mem::take(&mut self.given);
        let same = common(&given, text);
        for _ in given[same..].chars() {
            let delete = Stroke::new("backspace", Mods::NONE);
            let item = Item::Key(delete, Phase::Press);
            self.outbox.push(to.clone(), item, true);
        }
        (text.len() > same).then(|| text[same..].into())
    }

    /// The core changed a field's text or caret itself, or ended the word at
    /// the terminal: UIKit must not go on with a syllable that is not where
    /// it was.
    pub(crate) fn edited_syllable(&mut self) {
        self.retell |= self.syllable;
    }

    /// The cursor is back before UIKit was quiet, so before it was told: it
    /// goes on with what it has, and so does the place.
    pub(crate) fn resume(&mut self) {
        let place = self.place.clone();
        // Two places that are gone are not the same place, and what UIKit did
        // with a key that nobody knows of may have ended the composition.
        let back = place != Place::Nowhere && !self.hidden;
        let Some(leaving) = self
            .leaving
            .take_if(|leaving| back && leaving.owner == place)
        else {
            return;
        };
        if !matches!(place, Place::Terminal(_)) {
            // A field kept its marked text.
        } else if ends_in_syllable(&leaving.text) {
            self.terminal.set_text(&leaving.text);
            self.given.clear();
        } else {
            self.terminal.mark(None, &leaving.text, None);
        }
    }

    /// Whether `text` ends in a syllable that UIKit can still take back.
    pub(crate) fn opens_syllable(&self, text: &str) -> bool {
        self.latch.is_empty() && matches!(self.place, Place::Terminal(_)) && ends_in_syllable(text)
    }

    /// UIKit edits the word, or starts one.
    pub(crate) fn edit_word<C>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        out: &mut Out<T, C>,
    ) {
        if !self.has_open_word() {
            out.push(Effect::EndSelection);
        }
        let range = range.filter(|range| range.end <= self.terminal.len());
        self.terminal.insert(range, text);
        if text.is_empty() {
            // UIKit deletes to insert something else, or the next key says
            // what the program is to have.
            return;
        }
        let word = self.terminal.text().to_owned();
        if word == self.given {
            // It inserts again what it took back, to go on behind it.
        } else if ends_in_syllable(&word) {
            let last = word.chars().next_back().map_or(0, char::len_utf8);
            self.give(&word[..word.len() - last], out);
            self.forget_front();
        } else {
            self.give(&word, out);
            self.given.clear();
            self.terminal = Document::default();
        }
    }

    /// How many syllables of a word stay to read back. A search that is to
    /// come to an end takes few.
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
            let rest = self.terminal.text()[at..].to_owned();
            self.terminal.set_text(&rest);
            self.given = self.given[at..].into();
        }
    }

    /// A Delete that UIKit can no longer be given takes the last character of
    /// the composition, which ends with that.
    pub(crate) fn shorten<C>(&mut self, out: &mut Out<T, C>) {
        let marked = self.document().and_then(|document| document.marked());
        let Some(marked) = marked else {
            return;
        };
        let mut text = self
            .document()
            .map_or_else(String::new, |document| document.marked_text().to_owned());
        let whole = text.clone();
        text.pop();
        if text.is_empty() {
            self.drop_composition();
            return;
        }
        match self.place {
            Place::Terminal(_) => self.terminal.mark(Some(marked), &text, None),
            Place::Field(id) => {
                if let Some(document) = self.document_mut(id) {
                    document.mark(Some(marked), &text, None);
                }
            }
            Place::Nowhere => {}
        }
        self.finish(out);
        if let Some(settled) = &mut self.settled {
            // UIKit has all of it until it is told.
            settled.text = whole;
        }
    }

    /// Whether UIKit is to have this Delete: it takes a syllable apart, or a
    /// composition that has only begun.
    pub(crate) fn takes_syllable_apart(&self, stroke: &Stroke) -> bool {
        if stroke.key != "backspace" || !stroke.mods.is_empty() || !self.native.responder {
            return false;
        }
        if self.awaits_delete() {
            // One at a time: whether UIKit finds something to delete shows
            // only by what it does.
            return false;
        }
        // The same for a letter that UIKit still has: its own queue keeps the
        // order. A Delete that comes back from there was before the letter.
        let coming = self.world.options.arrival == Arrival::AnyTime
            && self.late.is_empty()
            && self.pressed
            && !self.hidden
            && self
                .awaited
                .iter()
                .any(|one| !one.delete && one.place == self.place);
        if coming || (self.has_open_word() && !self.waiting().0.is_empty()) {
            return true;
        }
        // Any other text of a field is the core's to delete.
        self.busy
            && matches!(self.place, Place::Field(_))
            && self.document().is_some_and(|document| {
                let caret = document.selected();
                let before = &document.text()[..document.byte(caret.start)];
                caret.is_empty() && document.marked().is_none() && ends_in_syllable(before)
            })
    }

    /// A Delete that no person pressed: the place changed with a key on its
    /// way, and with that key UIKit takes the syllable of the old place back.
    /// It finds no text to select there and sends the key.
    pub(crate) fn takes_back(&self, stroke: &Stroke) -> bool {
        self.left.is_some()
            && !self.pressed
            && stroke.key == "backspace"
            && stroke.mods == Mods::NONE
    }

    pub(crate) fn take_back<C>(&mut self, out: &mut Out<T, C>) {
        self.pop_delete();
        if let Some(leaving) = &mut self.leaving {
            leaving.text.pop();
        } else if let Some(Place::Field(id)) = self.left
            && let Some(document) = self.document_mut(id)
            && document.selected().is_empty()
        {
            document.delete(true, crate::document::Step::Char);
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
    }
    /// UIKit did what the oldest Delete asked for.
    pub(crate) fn pop_delete(&mut self) {
        self.awaited.pop_front_if(|one| one.delete);
    }

    /// Text comes that was typed after these, so they found nothing to
    /// delete. The place they were pressed in still gets them.
    pub(crate) fn idle_deletes<M: Keymap>(&mut self, keys: &mut M, out: &mut Out<T, M::Command>) {
        while let Some(one) = self.awaited.pop_front_if(|one| one.delete) {
            self.delete_anyway(one.place, keys, out);
        }
    }

    pub(crate) fn delete_anyway<M: Keymap>(
        &mut self,
        place: Place<T>,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        if let Some(leaving) = &mut self.leaving
            && leaving.owner == place
            && leaving.text.pop().is_some()
        {
            // What was typed there last did not go out yet.
            return;
        }
        let delete = Stroke::new("backspace", Mods::NONE);
        if place == self.place {
            self.press(&delete, false, keys, out);
        } else {
            self.press_elsewhere(place, delete, keys, out);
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
            self.pop_delete();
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

    /// Where the key works whose text comes in parts.
    pub(crate) fn taken_from(&self) -> Place<T> {
        let front = self.awaited.front().filter(|one| !one.delete);
        front.map_or_else(|| self.place.clone(), |one| one.place.clone())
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
