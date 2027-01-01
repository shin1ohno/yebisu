//! Numbers for places, and the world in those numbers. The names of
//! terminals stay here: a trace is given their numbers.
use std::collections::VecDeque;

use super::{
    held::new_text,
    word::{Count, Cursor, Id, Said, Span, Spot, Word},
};
use crate::{
    core::Core,
    effect::Effect,
    syllable::WORD,
    world::{Accept, Dest, FieldId, Layer, LayerId, World},
};

/// The names one kind of place can have at a time. The one that was not
/// asked for the longest time is forgotten beyond it.
const NAMES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Names<K> {
    /// The one asked for last is at the end.
    known: VecDeque<(K, Id)>,
    given: u16,
}

impl<K> Default for Names<K> {
    fn default() -> Self {
        Self {
            known: VecDeque::new(),
            given: 0,
        }
    }
}

impl<K: Clone + PartialEq> Names<K> {
    fn id(&mut self, key: &K) -> Id {
        if let Some(at) = self.known.iter().position(|(known, _)| known == key) {
            let id = self.known[at].1;
            if let Some(known) = self.known.remove(at) {
                self.known.push_back(known);
            }
            return id;
        }
        self.given = self.given.saturating_add(1);
        if self.known.len() >= NAMES {
            self.known.pop_front();
        }
        self.known.push_back((key.clone(), Id(self.given)));
        Id(self.given)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Places<T> {
    terms: Names<T>,
    asked: Names<u64>,
    layers: Names<LayerId>,
    fields: Names<FieldId>,
    pastes: Names<u64>,
}

impl<T> Default for Places<T> {
    fn default() -> Self {
        Self {
            terms: Names::default(),
            asked: Names::default(),
            layers: Names::default(),
            fields: Names::default(),
            pastes: Names::default(),
        }
    }
}

impl<T: Clone + PartialEq> Places<T> {
    pub(crate) fn field(&mut self, id: FieldId) -> Id {
        self.fields.id(&id)
    }
    pub(crate) fn paste(&mut self, id: u64) -> Id {
        self.pastes.id(&id)
    }
    /// Where `effect` puts something, if it does.
    pub(crate) fn spot<C>(&mut self, effect: &Effect<T, C>) -> Option<Spot> {
        match effect {
            Effect::Send(target, _) => Some(Spot::Term(self.terms.id(target))),
            Effect::Field(field, _) => Some(Spot::Field(self.fields.id(field))),
            _ => None,
        }
    }

    fn cursor(&mut self, dest: &Dest<T>) -> Cursor {
        match dest {
            Dest::Gone => Cursor::Gone,
            Dest::Expected(asked) => Cursor::Expected(self.asked.id(asked)),
            Dest::Pending(target) => Cursor::Pending(self.terms.id(target)),
            Dest::Live(target) => Cursor::Live(self.terms.id(target)),
        }
    }

    fn layer(&mut self, layer: &Layer, words: &mut Vec<Word>) {
        let start = layer.start.map(|start| self.fields.id(&start));
        words.push(Word::Layer(self.layers.id(&layer.id), start));
        for field in &layer.fields {
            words.push(Word::Field {
                id: self.fields.id(&field.id),
                digits: field.accept == Accept::Digits,
                enabled: field.enabled,
            });
        }
    }

    /// What `new` holds and `old` did not, without the `Sync` that ends it.
    pub(crate) fn change(&mut self, old: &World<T>, new: &World<T>) -> Vec<Word> {
        let mut words = Vec::new();
        if old.options != new.options {
            words.push(Word::Options(new.options));
        }
        // A terminal out of view matters only if something can still be meant
        // for it, so if it had the cursor or is an answer.
        let before: Vec<T> = self
            .terms
            .known
            .iter()
            .map(|(term, _)| term.clone())
            .collect();
        if old.dest != new.dest {
            words.push(Word::Dest(self.cursor(&new.dest)));
        }
        for (asked, target) in &new.answers {
            words.push(Word::Answer(self.asked.id(asked), self.terms.id(target)));
        }
        for asked in old.waits.iter().filter(|one| !new.waits.contains(one)) {
            words.push(Word::Waits(self.asked.id(asked), false));
        }
        for asked in new.waits.iter().filter(|one| !old.waits.contains(one)) {
            words.push(Word::Waits(self.asked.id(asked), true));
        }
        for (target, id) in &self.terms.known {
            let is = new.reach.contains(target);
            let was = before.contains(target) && old.reach.contains(target);
            if is != was {
                words.push(Word::Reach(*id, is));
            }
        }
        let same = old
            .layers
            .iter()
            .zip(&new.layers)
            .take_while(|(old, new)| old == new)
            .count();
        if same < old.layers.len() || same < new.layers.len() {
            words.push(Word::Layers(Count::new(same)));
        }
        for layer in &new.layers[same..] {
            self.layer(layer, &mut words);
        }
        words
    }

    /// The calls that bring a new core to the state of `core`, which holds
    /// and waits for nothing.
    pub(crate) fn state(&mut self, core: &Core<T>) -> Vec<Word> {
        let mut words = Vec::new();
        if core.word != WORD {
            words.push(Word::Keeps(Count::new(core.word)));
        }
        // A surface can be without a cursor though it has a field to start in
        // by now: it had none to start in as it opened.
        let mut world = core.world.clone();
        for layer in &mut world.layers {
            let has = core.focus.iter().any(|(id, _)| *id == layer.id);
            layer.start = layer.start.filter(|_| has);
        }
        words.extend(self.change(&World::default(), &world));
        if core.world != World::default() {
            words.push(Word::Sync);
        }
        for layer in &core.world.layers {
            let at = core.focus.iter().find(|(id, _)| *id == layer.id);
            let at = at.map(|(_, field)| *field);
            if let Some(field) = at.filter(|_| at != layer.start) {
                words.push(Word::Focus(self.fields.id(&field)));
            }
            for (id, document) in &core.fields {
                if document.is_empty() || !layer.fields.iter().any(|field| field.id == *id) {
                    continue;
                }
                let field = self.fields.id(id);
                words.push(Word::Fill(field, new_text(document.text())));
                let end = document.len()..document.len();
                let selected = document.selected();
                if selected != end {
                    let len = Count::new(selected.end - selected.start);
                    words.push(Word::SelectIn(field, Count::new(selected.start), len));
                }
            }
        }
        let down = Count::new(core.native.keys_down);
        let see = Word::See(core.native.responder, down);
        words.push(see);
        if down.get() > 0 {
            // A key that is down already is no press.
            words.push(see);
        }
        if core.busy {
            // It changes nothing but that UIKit has spoken.
            words.push(Word::Insert(Span::None, Said::default()));
        }
        words
    }
}
