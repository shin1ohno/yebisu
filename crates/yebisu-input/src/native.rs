//! Text from UIKit: typed by the software keyboard, an input source or
//! dictation. All of it is for the document UIKit works on, the one of the
//! front (rule 3 of `core`), whatever the person sees by now.
use std::ops::Range;

use crate::{
    core::{Coming, Core, Ending, Out},
    document::{Document, Step},
    effect::{Effect, Item, Keymap, Route, Why},
    field::Taken,
    key::{Mods, Stroke},
    outbox::refuse,
    press::{Claim, Held},
    syllable::{ends_in_syllable, is_zhuyin},
    world::{FieldId, Place, Slot},
};

/// How often a Space that changes nothing has the same text marked (F87).
const SPACE: u8 = 3;

impl<T: Clone + PartialEq> Core<T> {
    /// The place shown now has marked text, or a syllable that waits.
    pub fn composing(&self) -> bool {
        self.front == self.place && self.front_composing()
    }

    /// A composition at the cursor goes on, and the next key is for it. The
    /// document can have marked text that a press is not for: of the place
    /// before, or one that a key which waits is to end.
    pub fn composes(&self) -> bool {
        let here = self.front == self.place && self.place.is_text();
        here && self.is_marked() && self.late.is_empty()
    }

    /// The same where UIKit works.
    pub(crate) fn front_composing(&self) -> bool {
        self.has_open_word() || self.is_marked()
    }

    /// UIKit has marked text there.
    pub(crate) fn is_marked(&self) -> bool {
        self.front_document()
            .is_some_and(|document| document.marked().is_some())
    }

    fn front_document(&self) -> Option<&Document> {
        match &self.front {
            Place::Field(id) => self.field(*id),
            _ => Some(&self.scratch),
        }
    }

    fn front_document_mut(&mut self) -> Option<&mut Document> {
        match self.front {
            Place::Field(id) => self.document_mut(id),
            _ => Some(&mut self.scratch),
        }
    }

    /// `insertText:`, `replaceRange:withText:`, the end of a composition, or
    /// a deletion inside one.
    pub fn insert<M: Keymap>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        keys: &mut M,
    ) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if self.deaf {
            self.refuse_late(text, &mut out);
            return out;
        }
        if range.is_none()
            && let Some(typed) = text.strip_suffix('\r')
            && !typed.is_empty()
        {
            // Return after a dead key: UIKit inserts both as one string.
            let mut out = self.insert(None, typed, keys);
            let enter = Stroke::new("enter", Mods::NONE);
            self.press_elsewhere(self.front.clone(), &enter, Mods::NONE, keys, &mut out);
            self.outbox.flush(&self.world, &mut out);
            return out;
        }
        if range.is_none() && text == "\t" {
            // Tab on a software keyboard, or behind a sign in Pinyin (F90).
            self.end_ended(&mut out);
            let tab = Stroke::new("tab", Mods::NONE);
            self.press_elsewhere(self.front.clone(), &tab, Mods::NONE, keys, &mut out);
            self.outbox.flush(&self.world, &mut out);
            self.stale = true;
            self.ask(&mut out);
            return out;
        }
        let whole = range.is_some() && range == self.front_document().and_then(Document::marked);
        let known = self.ended && whole && text == self.front_text();
        if known || (!text.is_empty() && text == self.over) {
            // It says so again, as whenever it resigns (F44), or of text that
            // is over here.
            return out;
        }
        if !text.is_empty() || !self.awaits_delete() {
            let deletes = text.is_empty() && !self.is_marked() && self.latch.is_empty();
            if deletes && self.deletes_accent() {
                // UIKit does not know of it and selected the character before
                // it, also of a Korean word that waits.
                self.unselect(range.as_ref());
                self.stale = true;
                self.ask(&mut out);
                return out;
            }
            self.leave_accent(&mut out);
        }
        let ending = std::mem::take(&mut self.ending);
        // It says nothing of a key behind the one that ends the word.
        let ends = whole && !text.is_empty();
        let sign = range.is_none() && ending == Ending::Inserted && self.is_its_sign(text);
        self.busy = true;
        self.end_ended(&mut out);
        let again = !ends && !sign && self.follows_delete(range.as_ref(), text);
        if ends && ending == Ending::Marked && text == self.front_text() {
            self.ending = Ending::Inserted;
        }
        let text = if range.is_none() {
            let text = self.part_from_accent(self.without_old(text), &mut out);
            if text.is_empty() {
                self.outbox.flush(&self.world, &mut out);
                self.ask(&mut out);
                return out;
            }
            text
        } else {
            text.to_owned()
        };
        // The end of a composition is no text of a key.
        if !text.is_empty() && !again && !whole && !sign {
            self.pop_text();
        }
        if !text.is_empty() {
            // Behind a deletion UIKit still is in the word (F50).
            self.syllable = ends_in_syllable(&text);
        }
        if self.has_open_word() {
            self.edit_word(range, &text, &mut out);
        } else if self.is_marked() {
            self.end_composition(range, &text, &mut out);
        } else {
            match self.front.clone() {
                Place::Terminal(_) if ends_in_syllable(&text) && !self.takes_keys(keys) => {
                    self.edit_word(None, &text, &mut out);
                }
                Place::Terminal(to) => {
                    self.type_text(to, &text, keys, &mut out);
                    // A jamo that was used as a key is no syllable to go on
                    // with.
                    self.edited();
                }
                Place::Field(id) => {
                    // UIKit thinks it is there as it was given.
                    let taken = self.try_insert(id, range.clone(), &text, &mut out);
                    self.stale |= taken != Taken::Whole;
                    if taken == Taken::Refused && text.is_empty() {
                        self.unselect(range.as_ref());
                    }
                }
                Place::Nowhere => {
                    // UIKit reads it back until it is told.
                    self.scratch.insert(range, &text);
                    self.keep_the_end();
                    if !text.is_empty() {
                        refuse(Why::NoCursor, &mut out);
                    }
                }
            }
        }
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// `setMarkedText:selectedRange:`. `selected` is relative to `text`.
    pub fn mark<M: Keymap>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        keys: &mut M,
    ) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if self.deaf {
            // It goes on with what it marked before.
            let typed = self.typed;
            self.pop_text();
            self.typed |= typed;
            // It has the text marked now, and would take the next key for that.
            self.stale |= !text.is_empty();
            self.can_come_again(text);
            self.refuse_late(text, &mut out);
            return out;
        }
        let again = !text.is_empty() && text == self.done && !self.is_marked();
        let repeats = self.letters_down() > 0 && !self.done_for_good;
        if again && self.coming.is_empty() && !repeats {
            // No key typed it: UIKit has the word again and has to be told.
            self.stale = true;
            self.ask(&mut out);
            return out;
        }
        self.leave_accent(&mut out);
        self.busy = true;
        let whole = text;
        self.end_ended(&mut out);
        let text = self.without_old(text);
        let marked = self.is_marked();
        self.zhuyin = is_zhuyin(text) || (marked && self.zhuyin);
        let deletes = self.coming.front() == Some(&Coming::Delete);
        let goes_on = text != self.front_text() && text.starts_with(self.front_text());
        self.ending = Ending::No;
        if marked && text == self.front_text() {
            // Only its candidates are new (F16), or a Space changed nothing.
            self.same += u8::from(self.coming.front() == Some(&Coming::Text));
            if self.same == SPACE {
                self.pop_text();
                self.same = 0;
            }
            self.marks_a_word();
        } else if marked && deletes && goes_on {
            // A letter that repeated before that Delete went down.
        } else if marked && (deletes || is_shorter(text, self.front_text())) {
            // What it makes of the rest can be written in another way.
            self.pop_delete();
        } else {
            self.forget_deletes();
            if !text.is_empty() {
                self.pop_text();
            }
            if marked && !goes_on {
                self.marks_a_word();
            }
        }
        if text != self.front_text() {
            self.same = 0;
        }
        self.took.clear();
        if self.has_open_word() && !text.is_empty() {
            // Another input source.
            self.finish(&mut out);
        }
        if marked && text.is_empty() {
            self.end_composition(range, "", &mut out);
        } else if marked {
            if self.front == Place::Nowhere && text != self.refused {
                refuse(Why::NoCursor, &mut out);
                self.refused = text.into();
            }
            self.set_marked(range, text, selected);
        } else if !text.is_empty() {
            let goes_on = std::mem::take(&mut self.rest) == text;
            if (goes_on || !self.takes_as_key(text, keys, &mut out))
                && !self.start_composition(range, text, selected, &mut out)
            {
                self.can_come_again(whole);
                self.over = whole.into();
                self.stale = true;
            }
        }
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// The composition ends with the text it has: UIKit says so itself.
    pub fn unmark<M: Keymap>(&mut self, _: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        if self.is_marked() {
            let text = self.front_text().to_owned();
            self.end_composition(None, &text, &mut out);
        } else {
            self.finish(&mut out);
        }
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// UIKit moves the caret in the document it works on.
    pub fn select(&mut self, range: Range<usize>) {
        if self.deaf {
            // It counts in a text that is not there any more.
            return;
        }
        if let Some(document) = self.front_document_mut() {
            document.select(range);
        }
    }

    /// The app moves the caret in a field, as for a tap or a name to replace.
    /// UIKit is told if it works on a syllable there. A composition keeps its
    /// caret.
    pub fn select_in<C>(&mut self, id: FieldId, range: Range<usize>) -> Out<T, C> {
        let mut out = Vec::new();
        if self.front == Place::Field(id) {
            if self.is_marked() {
                return out;
            }
            self.edited();
        }
        if let Some(document) = self.document_mut(id) {
            document.select(range);
        }
        self.ask(&mut out);
        out
    }

    /// Text for nobody can go on for ever; UIKit reads only its end.
    fn keep_the_end(&mut self) {
        let text = self.scratch.text();
        let much = text.chars().count().saturating_sub(self.word);
        if much > 0 {
            let end: String = text.chars().skip(much).collect();
            self.scratch.set_text(&end);
        }
    }

    /// It matters only if more keys are on their way.
    fn marks_a_word(&mut self) {
        if !self.coming.is_empty() {
            self.ending = Ending::Marked;
        }
    }

    /// Whether `text` comes from the key that has just ended a word. With more
    /// keys on their way only a sign can be told from the text of the next.
    fn is_its_sign(&self, text: &str) -> bool {
        let sign = !text.contains(|char: char| char.is_alphanumeric() || char.is_whitespace());
        sign || !self.coming.contains(&Coming::Text)
    }

    /// `text` without what UIKit still has marked and is over here.
    fn without_old<'t>(&self, text: &'t str) -> &'t str {
        text.strip_prefix(self.over.as_str()).unwrap_or(text)
    }

    /// Text for a field that a job reads by now, or that the app has replaced.
    fn refuse_late<C>(&mut self, text: &str, out: &mut Out<T, C>) {
        if !self.over.is_empty() && text != self.over {
            refuse(Why::FieldRefused, out);
        }
        self.ask(out);
    }

    /// UIKit selected `range` to delete it, and it stays.
    fn unselect(&mut self, range: Option<&Range<usize>>) {
        if let Some(document) = self.front_document_mut()
            && range == Some(&document.selected())
        {
            let end = document.selected().end;
            document.select(end..end);
        }
    }

    /// UIKit ended a composition, and more of its text comes: it did not do so
    /// for the key that waits.
    fn end_ended<C>(&mut self, out: &mut Out<T, C>) {
        if std::mem::take(&mut self.ended) {
            let stale = self.stale;
            self.finish(out);
            self.stale = stale;
        }
    }

    /// A latch or a prefix waits for a key, and this letter is it: an input
    /// source must not take it for a word.
    fn takes_as_key<M: Keymap>(
        &mut self,
        text: &str,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> bool {
        let Place::Terminal(to) = self.front.clone() else {
            return false;
        };
        let Some(stroke) = Stroke::from_text(text).filter(|_| self.takes_keys(keys)) else {
            return false;
        };
        self.over = text.into();
        self.stale = true;
        self.tap_text(to, stroke, keys, out);
        true
    }

    /// Returns whether the front takes it.
    fn start_composition<C>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        out: &mut Out<T, C>,
    ) -> bool {
        match self.front {
            Place::Nowhere => {
                refuse(Why::NoCursor, out);
                self.refused = text.into();
            }
            Place::Terminal(_) => {
                if self.front == self.place {
                    out.push(Effect::EndSelection);
                }
            }
            Place::Field(id) => {
                if !self.takes_at(id, range.clone(), &self.as_taken(id, text)) {
                    refuse(Why::FieldRefused, out);
                    return false;
                }
            }
        }
        self.set_marked(range, text, selected);
        true
    }

    fn set_marked(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let mut rest = None;
        if let Some(document) = self.front_document_mut() {
            // A commit in parts marks its first part alone, and then the rest.
            let old = document.marked_text();
            if old != text {
                rest = Some(old.strip_prefix(text).unwrap_or_default().to_owned());
            }
            // Only a range inside the text it has can be meant.
            let range = range.filter(|range| range.end <= document.len());
            document.mark(range, text, selected);
        }
        if let Some(rest) = rest {
            self.rest = rest;
        }
    }

    /// UIKit replaces the marked text, or a part of it, with `text`. Unless it
    /// is a part, the composition is over, for UIKit as well.
    fn end_composition<C>(&mut self, range: Option<Range<usize>>, text: &str, out: &mut Out<T, C>) {
        let Some(document) = self.front_document_mut() else {
            return;
        };
        let marked = document.marked_text().to_owned();
        if let Some(range) = &range
            && document.edit_marked(range, text)
        {
            return;
        }
        if marked == text && !self.late.is_empty() {
            // A key waits that can be meant for this composition, or a paste.
            self.ended = self.native.responder || !self.keeps_a_key();
            return;
        }
        self.coming.pop_front_if(|one| *one == Coming::Hidden);
        self.over.clear();
        // Without a Return a letter that is held down can type the same again.
        let accepted = |held: &Held<T>| held.key == "enter" && held.claim == Claim::Native;
        if marked == text && self.held.iter().any(accepted) {
            self.ends(&marked);
            self.no_letter_repeats();
        }
        if marked != text {
            let rest = marked.strip_prefix(text).filter(|_| !text.is_empty());
            self.rest = rest.unwrap_or_default().into();
        }
        self.commit(text, out);
    }

    /// The front gets `text` in place of what is marked there.
    fn commit<C>(&mut self, text: &str, out: &mut Out<T, C>) {
        let front = self.front.clone();
        match front {
            // A field takes it out of its own text.
            Place::Field(_) => {}
            _ => self.scratch = Document::default(),
        }
        self.same = 0;
        self.hand_over(&front, text, out);
    }

    /// The core ends the composition with the text it has. UIKit is told.
    pub(crate) fn finish<C>(&mut self, out: &mut Out<T, C>) {
        self.ended = false;
        self.rest.clear();
        if self.has_open_word() {
            self.give_word(out);
            self.stale = true;
        } else if self.is_marked() {
            let text = self.front_text().to_owned();
            self.ends(&text);
            self.commit(&text, out);
            self.stale = true;
        }
    }

    /// The word that keys typed last. UIKit can mark it once more, so a touch
    /// that types the same is not told from that.
    pub fn last_word(&self) -> &str {
        &self.done
    }

    /// The composition `marked` is over. On a software keyboard the next touch
    /// can mark the same text again, so only keys count.
    fn ends(&mut self, marked: &str) {
        self.done_for_good = false;
        self.done = if self.typed {
            marked.into()
        } else {
            String::new()
        };
    }

    /// The app ended what UIKit has marked, or never took it. UIKit is told,
    /// and can mark `text` once more all the same.
    pub(crate) fn can_come_again(&mut self, text: &str) {
        if !text.is_empty() {
            self.ends(text);
            self.no_letter_repeats();
        }
    }

    /// The core ends the composition and its text goes nowhere: Escape, or a
    /// key that means "stop" to the program.
    pub(crate) fn drop_composition(&mut self) {
        self.ended = false;
        self.rest.clear();
        let marked = self.front_text().to_owned();
        self.ends(&marked);
        if let Some(document) = self.front_document_mut() {
            document.cancel();
            self.stale = true;
        }
    }

    /// A Delete that UIKit can no longer be given takes the last character of
    /// the composition, which ends with that.
    pub(crate) fn shorten<C>(&mut self, out: &mut Out<T, C>) {
        let marked = self.front_text().to_owned();
        self.ends(&marked);
        let mut text = self.front_document().cloned().unwrap_or_default();
        text.set_text(self.front_text());
        text.delete(true, Step::Char);
        let text = text.text();
        if text.is_empty() {
            self.drop_composition();
        } else {
            self.commit(text, out);
            self.stale = true;
        }
    }

    /// The app lets nobody change a field while a job reads it. The job has
    /// what is composed there, so the composition ends with it.
    pub(crate) fn end_in_a_busy_field<C>(&mut self, out: &mut Out<T, C>) {
        if let Place::Field(id) = self.front
            && self.world.field(id).is_some_and(|field| !field.enabled)
            && self.is_marked()
        {
            let shown = self.front_text().to_owned();
            self.commit_in_field(id, &shown.replace(crate::core::GAP, ""), out);
            self.can_come_again(&shown);
            self.over = shown;
            self.stale = true;
            self.deaf = true;
        }
    }

    /// Text for a terminal, that no KeyDown brought.
    fn type_text<M: Keymap>(
        &mut self,
        to: Slot<T>,
        text: &str,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        if text.is_empty() {
            return;
        }
        if self.takes_keys(keys) {
            if let Some(stroke) = Stroke::from_text(text) {
                self.tap_text(to, stroke, keys, out);
                return;
            }
            // No key types this: the chord is over and the text is typed.
            keys.disarm();
            self.latch = Mods::NONE;
        }
        if self.front == self.place {
            out.push(Effect::EndSelection);
        }
        self.send(to, Item::Text(text.into()), true, out);
    }

    /// A key that arrived as text goes down and up at once.
    fn tap_text<M: Keymap>(
        &mut self,
        to: Slot<T>,
        mut stroke: Stroke,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        let latched = std::mem::take(&mut self.latch);
        stroke.mods = stroke.mods.with(latched);
        let at = self.front.kind();
        match keys.route(at, &stroke) {
            Route::Run(command) => out.push(Effect::Run(command, at)),
            Route::Swallow => {}
            Route::Type => self.tap_terminal(to, &stroke, latched, out),
        }
    }
}

/// Whether a Delete makes `new` of the composition `old`. A letter can make
/// it shorter as well, but then its end is another one (`sh` and `し`). Pinyin
/// moves the gaps between its syllables.
pub(crate) fn is_shorter(new: &str, old: &str) -> bool {
    let bare = |text: &str| text.replace([' ', '\'', crate::core::GAP], "");
    let (new, old) = (bare(new), bare(old));
    new != old && old.starts_with(&new)
}
