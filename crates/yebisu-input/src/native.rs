//! Text from UIKit: typed by the software keyboard, an input source, a dead
//! key or dictation. A callback names neither the key nor the composition it
//! comes from, so the core tells them apart by what it knows was pressed.
use std::{borrow::Cow, ops::Range};

use crate::{
    core::{Age, Awaited, Core, Leaving, Out, Typed},
    document::Document,
    effect::{Effect, FieldEvent, Item, Keymap, Phase, Why},
    key::{Mods, Stroke},
    outbox::refuse,
    syllable::ends_in_syllable,
    world::{Accept, Arrival, FieldId, Place, Slot},
};

impl<T: Clone + PartialEq> Core<T> {
    /// The place shown now has marked text, or a syllable that waits.
    pub fn composing(&self) -> bool {
        self.has_open_word()
            || self
                .document()
                .is_some_and(|document| document.marked().is_some())
    }

    /// `insertText:`, `replaceRange:withText:`, the end of a composition, or
    /// a deletion inside one.
    pub fn insert<M: Keymap>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        keys: &mut M,
    ) -> Out<T, M::Command> {
        if range.is_none()
            && let Some(typed) = text.strip_suffix('\r')
            && !typed.is_empty()
        {
            // Return after a dead key: UIKit inserts both as one string.
            // It is for the place the accent was typed in.
            let left = self.leaving.as_ref().map(|leaving| &leaving.owner);
            let place = left.or(self.left.as_ref()).unwrap_or(&self.place);
            let place = place.clone();
            let mut out = self.insert(None, typed, keys);
            let enter = Stroke::new("enter", Mods::NONE);
            if place == self.place {
                out.extend(self.tap(&enter, keys));
            } else {
                self.settle(None, &mut out);
                self.press_elsewhere(place, enter, keys, &mut out);
                self.outbox.flush(&self.world, &mut out);
            }
            return out;
        }
        let mut out = Vec::new();
        self.dead = false;
        let text = if text.is_empty() {
            text
        } else if let Some(text) = self.beside_accent(text, &mut out) {
            text
        } else {
            self.said = true;
            self.ask(&mut out);
            return out;
        };
        self.busy = true;
        self.said = true;
        self.repeats |= self.has_own_key();
        let again = self.follows_delete(range.as_ref(), text, keys, &mut out);
        if let (Some(range), Place::Field(id), true, false) = (
            &range,
            self.place.clone(),
            text.is_empty(),
            self.composing(),
        ) {
            // A deletion in the text it reads here. It types nothing, so it
            // is not what a press waits for.
            self.insert_in_field(id, Some(range.clone()), "", &mut out);
            self.ask(&mut out);
            return out;
        }
        self.syllable = ends_in_syllable(text);
        self.part_ways(&mut out);
        if self.has_open_word() {
            self.note_typing(text);
            if !text.is_empty() && !again {
                self.awaited.pop_front();
            }
            self.edit_word(range, text, &mut out);
        } else if self.composing() {
            self.note_typing(text);
            if !text.is_empty() {
                self.awaited.pop_front_if(|one| !one.delete);
            }
            // Without a range the text is the input source's own; with one it
            // was read back from here.
            let own = if range.is_none() {
                self.without_prefix(text)
            } else {
                text.into()
            };
            // Only the part that was typed for a place left before: what is
            // marked here comes again.
            let rest = (own.is_empty() && !text.is_empty())
                .then(|| {
                    self.document()
                        .map(|document| document.marked_text().to_owned())
                })
                .flatten();
            let over = range.is_none() || own.is_empty();
            self.end_composition(range, &own, over, &mut out);
            if let Some(rest) = rest {
                self.rest = rest;
            }
        } else if self.takes_muted() || self.is_old(text, &mut out) || self.is_muted(text) {
            // It is over, or repeats a key whose place was left.
        } else {
            self.note_typing(text);
            let place = if again {
                self.taken_from()
            } else {
                self.typed_at(text)
            };
            self.mute_elsewhere(&place);
            let text = self.without_old(text);
            match place {
                Place::Terminal(_) if place == self.place => {
                    if self.opens_syllable(&text) && !keys.armed() {
                        self.edit_word(None, &text, &mut out);
                    } else {
                        self.type_text(&text, keys, &mut out);
                        // A jamo that was used as a key is no syllable to go
                        // on with.
                        self.edited_syllable();
                    }
                }
                Place::Terminal(_) if ends_in_syllable(&text) => {
                    // The next key can take it back.
                    self.settle(None, &mut out);
                    self.leaving = Some(Leaving {
                        owner: place,
                        text,
                        rest: String::new(),
                        age: Age::Fresh,
                    });
                }
                Place::Terminal(to) => self.send(to, Item::Text(text), true, &mut out),
                Place::Field(id) => self.insert_in_field(id, range, &text, &mut out),
                Place::Nowhere => {
                    if !text.is_empty() {
                        refuse(Why::NoCursor, &mut out);
                    }
                }
            }
        }
        self.run_late(keys, &mut out);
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
        if self.opens_accent(text, &mut out) {
            self.said = true;
            self.ask(&mut out);
            return out;
        }
        self.busy = true;
        self.said = true;
        self.repeats |= self.has_own_key();
        let shorter = self.composing()
            && self
                .document()
                .is_some_and(|document| is_shorter(text, document.marked_text()));
        self.took.clear();
        if shorter {
            self.pop_delete();
        } else {
            self.idle_deletes(keys, &mut out);
        }
        self.part_ways(&mut out);
        if self.has_open_word() {
            // Another input source.
            self.finish(&mut out);
        }
        let only_old = self.composing()
            && !text.is_empty()
            && !self.prefix.is_empty()
            && self.prefix.starts_with(text);
        if only_old {
            // The person deleted what is marked here, or UIKit commits what
            // was typed for the place before and marks the rest again.
            let rest = self.document().map(Document::marked_text);
            let rest = rest.unwrap_or_default().to_owned();
            self.prefix = text.into();
            self.end_composition(range, "", false, &mut out);
            self.rest = rest;
            self.ask(&mut out);
            return out;
        }
        let text = if self.composing() {
            self.without_prefix(text)
        } else if self.takes_muted() {
            self.prefix.clear();
            self.remember(text);
            self.ask(&mut out);
            return out;
        } else {
            // A Korean syllable is no part of it.
            let owner = self
                .leaving
                .as_ref()
                .filter(|leaving| !ends_in_syllable(&leaving.text))
                .map(|leaving| &leaving.owner);
            if owner.is_some() && self.awaited.front().map(|one| &one.place) == owner {
                // Another letter for the composition that left. It can have
                // changed the ones before it.
                self.awaited.pop_front();
                let text = self.without_prefix(text);
                self.note_typing(&text);
                self.muted = self.typing.take().or(self.muted.take());
                if let Some(leaving) = &mut self.leaving {
                    leaving.text = text;
                }
                self.ask(&mut out);
                return out;
            }
            if self.awaits_text() {
                // A new press: the composition that left is over.
                self.settle(None, &mut out);
            } else if text.is_empty() || self.is_late_mark(text, &mut out) {
                return out;
            }
            let new = self.without_old(text);
            if self.is_muted(&new) {
                // UIKit has it all as one composition from here on.
                self.prefix.clear();
                self.remember(text);
                self.ask(&mut out);
                return out;
            }
            new
        };
        if self.composing() {
            self.note_typing(&text);
            if !shorter {
                self.awaited.pop_front_if(|one| !one.delete);
            }
            if text.is_empty() {
                self.end_composition(range, "", false, &mut out);
            } else {
                self.set_marked(range, &text, selected);
            }
        } else if !text.is_empty() {
            let goes_on = std::mem::take(&mut self.rest) == text;
            self.note_typing(&text);
            let place = self.typed_at(&text);
            self.mute_elsewhere(&place);
            if place == Place::Nowhere {
                refuse(Why::NoCursor, &mut out);
                self.remember(&text);
            } else if place != self.place {
                // The first letter of a composition for a place that is gone
                // from view: it stays with that place.
                self.settle(None, &mut out);
                self.leaving = Some(Leaving {
                    owner: place,
                    text,
                    rest: String::new(),
                    age: Age::Fresh,
                });
            } else {
                if goes_on || !self.takes_as_key(&text, keys, &mut out) {
                    self.start_composition(range, &text, selected, &mut out);
                }
            }
        }
        self.run_late(keys, &mut out);
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    /// The composition ends with the text it has.
    pub fn unmark<M: Keymap>(&mut self, keys: &mut M) -> Out<T, M::Command> {
        let mut out = Vec::new();
        self.finish(&mut out);
        self.run_late(keys, &mut out);
        self.outbox.flush(&self.world, &mut out);
        self.ask(&mut out);
        out
    }

    pub fn select(&mut self, range: Range<usize>) {
        match &self.place {
            Place::Terminal(_) => self.terminal.select(range),
            Place::Field(id) => {
                let id = *id;
                if let Some(document) = self.document_mut(id) {
                    document.select(range);
                }
            }
            Place::Nowhere => {}
        }
    }

    /// The clipboard's text, for the field that asked with `FieldEvent::Paste`.
    pub fn paste_text<C>(&mut self, id: FieldId, text: &str) -> Out<T, C> {
        let mut out = Vec::new();
        self.edited_syllable();
        self.insert_in_field(id, None, text, &mut out);
        self.ask(&mut out);
        out
    }

    /// A latch or a prefix waits for a key, and this letter is it: an input
    /// source must not take it for a word.
    fn takes_as_key<M: Keymap>(
        &mut self,
        text: &str,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) -> bool {
        if !matches!(self.place, Place::Terminal(_)) || !(keys.armed() || !self.latch.is_empty()) {
            return false;
        }
        let Some(stroke) = Stroke::from_text(text) else {
            return false;
        };
        self.muted = self.typing.take().or(self.muted.take());
        self.remember(text);
        self.tap_text(stroke, keys, out);
        true
    }

    fn start_composition<C>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        out: &mut Out<T, C>,
    ) {
        match self.place {
            Place::Nowhere => {
                refuse(Why::NoCursor, out);
                self.remember(text);
                return;
            }
            Place::Terminal(_) => out.push(Effect::EndSelection),
            Place::Field(id) => {
                if !self.takes(id, &self.as_taken(id, text)) {
                    refuse(Why::FieldRefused, out);
                    self.remember(text);
                    return;
                }
            }
        }
        self.set_marked(range, text, selected);
    }

    fn set_marked(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let mut rest = None;
        let document = match &self.place {
            Place::Terminal(_) => Some(&mut self.terminal),
            Place::Field(id) => {
                let id = *id;
                self.document_mut(id)
            }
            Place::Nowhere => None,
        };
        if let Some(document) = document {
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

    /// UIKit replaces the marked text, or a part of it, with `text`. `over`:
    /// it then has no composition left either.
    fn end_composition<C>(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        over: bool,
        out: &mut Out<T, C>,
    ) {
        let place = self.place.clone();
        let document = match &place {
            Place::Terminal(_) => &mut self.terminal,
            Place::Field(id) => match self.document_mut(*id) {
                Some(document) => document,
                None => return,
            },
            Place::Nowhere => return,
        };
        let marked = document.marked_text();
        let rest = (marked != text).then(|| {
            let rest = marked.strip_prefix(text).filter(|_| !text.is_empty());
            rest.unwrap_or_default().to_owned()
        });
        if let Some(range) = &range
            && document.edit_marked(range, text)
        {
            return;
        }
        let whole = range.is_some() && range == document.marked();
        match place {
            Place::Terminal(to) => {
                self.terminal = Document::default();
                if !text.is_empty() {
                    self.send(to, Item::Text(text.into()), true, out);
                }
            }
            Place::Field(id) => self.commit_in_field(id, text, out),
            Place::Nowhere => {}
        }
        if over {
            self.prefix.clear();
        }
        if let Some(rest) = rest {
            self.rest = rest;
        }
        // An unmark is followed by an insertion of the same text at times.
        self.remember(if whole { text } else { "" });
        if let Some(settled) = &mut self.settled {
            settled.echo = settled.text == text;
        }
    }

    /// Text for the terminal shown now, that no KeyDown brought.
    pub(crate) fn type_text<M: Keymap>(
        &mut self,
        text: &str,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        let Place::Terminal(to) = self.place.clone() else {
            if let Place::Field(id) = self.place {
                self.insert_in_field(id, None, text, out);
            }
            return;
        };
        if text.is_empty() {
            return;
        }
        if keys.armed() || !self.latch.is_empty() {
            if let Some(stroke) = Stroke::from_text(text) {
                self.tap_text(stroke, keys, out);
                return;
            }
            // No key types this: the chord is over and the text is typed.
            keys.disarm();
            self.latch = Mods::NONE;
        }
        out.push(Effect::EndSelection);
        self.send(to, Item::Text(text.into()), true, out);
    }

    /// A key that arrived as text goes down and up at once.
    fn tap_text<M: Keymap>(
        &mut self,
        mut stroke: Stroke,
        keys: &mut M,
        out: &mut Out<T, M::Command>,
    ) {
        let Place::Terminal(to) = self.place.clone() else {
            return;
        };
        stroke.mods = stroke.mods.with(std::mem::take(&mut self.latch));
        match keys.route(self.place.kind(), &stroke) {
            crate::Route::Run(command) => out.push(Effect::Run(command, self.place.kind())),
            crate::Route::Swallow => {}
            crate::Route::Type => self.tap_terminal(to, stroke, out),
        }
    }

    pub(crate) fn tap_terminal<C>(&mut self, to: Slot<T>, mut stroke: Stroke, out: &mut Out<T, C>) {
        let options = self.world.options;
        if stroke.mods.has(Mods::COMMAND) && options.command_is_control {
            stroke.mods = stroke.mods.without(Mods::COMMAND).with(Mods::CONTROL);
        }
        out.push(Effect::EndSelection);
        let alone = stroke.mods.without(Mods::SHIFT).is_empty() || stroke.mods.has(Mods::COMMAND);
        if alone && let Some(text) = stroke.text.clone() {
            self.send(to, Item::Text(text), true, out);
            return;
        }
        self.send(
            to.clone(),
            Item::Key(stroke.clone(), Phase::Press),
            true,
            out,
        );
        if options.report_all {
            self.send(to, Item::Key(stroke, Phase::Release), true, out);
        }
    }

    pub(crate) fn insert_in_field<C>(
        &mut self,
        id: FieldId,
        range: Option<Range<usize>>,
        text: &str,
        out: &mut Out<T, C>,
    ) {
        let digits: String;
        let text = match self.world.field(id) {
            None => {
                refuse(Why::FieldClosed, out);
                return;
            }
            Some(field) if field.accept == Accept::Digits => {
                let half = self.as_taken(id, text);
                digits = half.chars().filter(char::is_ascii_digit).collect();
                if digits.trim() != half.trim() {
                    refuse(Why::FieldRefused, out);
                }
                &digits
            }
            Some(_) => text,
        };
        if text.is_empty() && range.is_none() {
            return;
        }
        if !self.takes(id, text) {
            refuse(Why::FieldRefused, out);
            return;
        }
        if let Some(document) = self.document_mut(id) {
            document.insert(range, text);
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
    }

    /// Composed text takes the place of the marked text. One the field cannot
    /// hold is refused, and the composition is over all the same.
    pub(crate) fn commit_in_field<C>(&mut self, id: FieldId, text: &str, out: &mut Out<T, C>) {
        let text = &*self.as_taken(id, text);
        let marked = self.field(id).map_or(0, |doc| doc.marked_text().len());
        let fits = self.fits(id, marked, text);
        if let Some(document) = self.document_mut(id) {
            if fits {
                document.insert(None, text);
            } else {
                document.cancel();
            }
            out.push(Effect::Field(id, FieldEvent::Changed));
        }
        if !fits {
            refuse(Why::FieldRefused, out);
        }
    }

    pub(crate) fn wants_digits(&self, id: FieldId) -> bool {
        let field = self.world.field(id);
        field.is_some_and(|field| field.accept == Accept::Digits)
    }

    /// `text` as the field takes it. What is marked stays as UIKit has it.
    fn as_taken<'t>(&self, id: FieldId, text: &'t str) -> Cow<'t, str> {
        if self.wants_digits(id) {
            half_width(text).into()
        } else {
            text.into()
        }
    }

    /// Whether the field takes `text` over its selection.
    fn takes(&self, id: FieldId, text: &str) -> bool {
        let selected = self.field(id).and_then(Document::selected_text);
        self.fits(id, selected.map_or(0, str::len), text)
    }

    /// Whether the field takes `text` in place of `replaced` bytes.
    fn fits(&self, id: FieldId, replaced: usize, text: &str) -> bool {
        let (Some(field), Some(document)) = (self.world.field(id), self.field(id)) else {
            return false;
        };
        field.enabled
            && document.text().len() - replaced + text.len() <= field.limit
            && match field.accept {
                Accept::Line => !text.chars().any(char::is_control),
                Accept::Digits => text.chars().all(|char| char.is_ascii_digit()),
            }
    }

    /// UIKit goes on with the composition here for a press that was made in
    /// another place: the composition ends with what was typed here.
    fn part_ways<C>(&mut self, out: &mut Out<T, C>) {
        let elsewhere =
            |awaited: &Awaited<T>| !awaited.muted && !awaited.delete && awaited.place != self.place;
        if self.composing() && self.awaited.front().is_some_and(elsewhere) {
            self.finish(out);
        }
    }

    /// The core ends the composition and its text goes nowhere: Escape, or a
    /// key that means "stop" to the program.
    pub(crate) fn drop_composition(&mut self) {
        let place = self.place.clone();
        let text = match &place {
            Place::Terminal(_) => std::mem::take(&mut self.terminal).text().to_owned(),
            Place::Field(id) => match self.document_mut(*id) {
                Some(document) => {
                    let text = document.marked_text().to_owned();
                    document.cancel();
                    text
                }
                None => return,
            },
            Place::Nowhere => return,
        };
        // A key still down repeats into a composition that is over.
        self.muted = self.typing.take().or(self.muted.take());
        self.remember(&text);
    }

    /// Remembers what a held hardware key types, to know its repeats.
    fn note_typing(&mut self, text: &str) {
        if !self.has_own_key() {
            self.typing = None;
            return;
        }
        if text.is_empty() {
            if let Some(typing) = &mut self.typing {
                typing.emptied = true;
            }
            return;
        }
        self.typing = text.chars().next_back().map(Typed::from);
        self.muted = None;
    }

    /// The text that comes is known to repeat a key whose place was left.
    fn takes_muted(&mut self) -> bool {
        self.awaited.pop_front_if(|awaited| awaited.muted).is_some()
    }

    /// Text came for another place: the key that typed it, if it is still
    /// down, has nothing to repeat here.
    fn mute_elsewhere(&mut self, place: &Place<T>) {
        if *place != self.place {
            self.muted = self.typing.take().or(self.muted.take());
        }
    }

    /// Whether the text only repeats a key whose place was left: no press
    /// that could have typed it is known. What a key repeats is not always
    /// what it typed first.
    fn is_muted(&self, text: &str) -> bool {
        !self.awaits_text()
            && self.leaving.is_none()
            && !text.is_empty()
            && self.muted.as_ref().is_some_and(|muted| {
                // Before UIKit was quiet it can be for the place that was left.
                (self.left.is_none() || muted.before)
                    && (!muted.emptied || text.ends_with(&muted.text))
            })
    }

    /// Where the text that comes now was typed: where the oldest press was
    /// made whose text is still to come, else here.
    pub(crate) fn typed_at(&mut self, text: &str) -> Place<T> {
        while let Some(awaited) = self.awaited.pop_front() {
            // An accent the layout held back comes with the next letter, and
            // belongs to that press.
            let with_next = awaited.dead
                && !self.awaited.is_empty()
                && self.world.options.arrival != Arrival::AnyTime;
            if !with_next && awaited.accent.is_none_or(|accent| text.ends_with(&accent)) {
                return awaited.place;
            }
        }
        self.left.clone().unwrap_or_else(|| self.place.clone())
    }

    /// Whether an insertion is the end of a composition that is over here.
    fn is_old<C>(&mut self, text: &str, out: &mut Out<T, C>) -> bool {
        let pressed = self.awaits_text();
        if let Some(leaving) = &self.leaving
            && (leaving.text == text || !pressed)
        {
            if !text.is_empty()
                && let Some(prefix) = self.prefix.strip_prefix(text)
            {
                // Only the part that came before it.
                self.prefix = prefix.into();
                return true;
            }
            let text = self.without_prefix(text);
            self.settle(Some(&text), out);
            // It has said its last word.
            self.settled = None;
            return true;
        }
        self.settle(None, out);
        if pressed {
            return false;
        }
        if let Some(settled) = &mut self.settled {
            if settled.is(text) {
                self.settled = None;
                return true;
            }
            // The first part of it: the rest is still to come.
            if !settled.echo
                && !text.is_empty()
                && let Some(rest) = settled.whole().strip_prefix(text)
            {
                settled.prefix.clear();
                settled.text = rest.into();
                return true;
            }
        }
        false
    }

    /// Whether marked text continues a composition that left with its place,
    /// or shortens one that ended here.
    fn is_late_mark<C>(&mut self, text: &str, out: &mut Out<T, C>) -> bool {
        if !self.awaits_text()
            && let Some(settled) = &mut self.settled
            && !settled.echo
            && let whole = settled.whole()
            && let Some(rest) = whole
                .strip_prefix(text)
                .or_else(|| (settled.rest == text).then_some(""))
        {
            // It is said again, or committed in parts: first a part of it
            // alone, and then the rest.
            settled.rest = rest.into();
            settled.prefix.clear();
            settled.text = text.into();
            return true;
        }
        if !self.awaits_text() && self.leaving.is_some() {
            let text = self.without_prefix(text);
            if !text.is_empty() && self.prefix.starts_with(&text) {
                return true;
            }
            let own_key = self.has_own_key();
            let Some(leaving) = &mut self.leaving else {
                return true;
            };
            let old = std::mem::replace(&mut leaving.text, text);
            let text = &leaving.text;
            if own_key
                && text.chars().count() > old.chars().count()
                && let Some(last) = text.chars().next_back()
            {
                // The key that typed it is down and repeats for nobody.
                self.muted = Some(last.into());
            }
            if !text.is_empty() && leaving.rest == *text {
                // The first part is committed, and this is the rest of it.
                leaving.rest.clear();
                self.prefix.clear();
                let owner = leaving.owner.clone();
                self.hand_over(&owner, &old, out);
            } else if old != *text {
                leaving.rest = old.strip_prefix(text.as_str()).unwrap_or_default().into();
            }
            return true;
        }
        false
    }

    /// `text` without the composition that ended here and that UIKit still
    /// puts in front of what is new.
    fn without_old(&mut self, text: &str) -> String {
        self.prefix = self
            .settled
            .as_ref()
            .map(|settled| settled.whole())
            .filter(|old| text.len() > old.len() && text.starts_with(old))
            .unwrap_or_default();
        self.without_prefix(text)
    }

    fn without_prefix(&self, text: &str) -> String {
        text.strip_prefix(&self.prefix).unwrap_or(text).into()
    }
}

/// An East Asian input source types the digits of a port as wide ones.
fn half_width(text: &str) -> String {
    let half = |char: char| match char {
        '\u{ff10}'..='\u{ff19}' => char::from_digit(u32::from(char) - 0xff10, 10),
        _ => None,
    };
    text.chars()
        .map(|char| half(char).unwrap_or(char))
        .collect()
}

/// Whether a Delete makes `new` of the composition `old`. A letter can make
/// it shorter as well, but then its end is another one (`sh` and `し`). Pinyin
/// moves the gaps between its syllables.
pub(crate) fn is_shorter(new: &str, old: &str) -> bool {
    let bare = |text: &str| text.replace([' ', '\'', '\u{2006}'], "");
    let (new, old) = (bare(new), bare(old));
    new != old && old.starts_with(&new)
}
