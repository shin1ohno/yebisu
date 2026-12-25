//! What the app showed, rebuilt from the words of a trace.
use yebisu_input::{
    Accept, Dest, Field, FieldId, Layer, LayerId, World,
    trace::word::{Cursor, Id, Word},
};

/// A terminal by its number in the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Term(pub u16);

/// A place letters are typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Spot {
    Term(u16),
    /// The terminal a request leads to.
    Asked(u16),
    Field(u16),
}

impl std::fmt::Display for Spot {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Term(term) => write!(f, "t{term}"),
            Self::Asked(asked) => write!(f, "r{asked}"),
            Self::Field(field) => write!(f, "f{field}"),
        }
    }
}

/// The world as told so far, and the cursor of each surface as a person who
/// sees it would say. The core's own idea of the place is not asked.
#[derive(Clone, Debug, Default)]
pub struct Stage {
    pub world: World<Term>,
    focus: Vec<(LayerId, FieldId)>,
}

impl Stage {
    /// Takes a word about the world; false for any other.
    pub fn takes(&mut self, word: &Word) -> bool {
        let world = &mut self.world;
        match *word {
            Word::Dest(cursor) => {
                world.dest = match cursor {
                    Cursor::Gone => Dest::Gone,
                    Cursor::Expected(Id(asked)) => Dest::Expected(asked.into()),
                    Cursor::Pending(Id(term)) => Dest::Pending(Term(term)),
                    Cursor::Live(Id(term)) => Dest::Live(Term(term)),
                };
            }
            Word::Layers(count) => world.layers.truncate(count.get()),
            Word::Layer(Id(layer), start) => world.layers.push(Layer {
                id: LayerId(layer),
                fields: Vec::new(),
                start: start.map(|Id(field)| FieldId(field)),
            }),
            Word::Field {
                id: Id(field),
                digits,
                enabled,
            } => {
                if let Some(layer) = world.layers.last_mut() {
                    layer.fields.push(Field {
                        accept: if digits { Accept::Digits } else { Accept::Line },
                        enabled,
                        // A trace does not say what fits.
                        ..Field::line(FieldId(field), usize::MAX)
                    });
                }
            }
            Word::Answer(Id(asked), Id(term)) => {
                world.answers.push((asked.into(), Term(term)));
            }
            Word::Waits(Id(asked), on) => {
                world.waits.retain(|one| *one != u64::from(asked));
                world.waits.extend(on.then_some(u64::from(asked)));
            }
            Word::Reach(Id(term), on) => {
                world.reach.retain(|one| *one != Term(term));
                world.reach.extend(on.then_some(Term(term)));
            }
            Word::Options(options) => world.options = options,
            _ => return false,
        }
        true
    }

    /// The change is complete. `before`: the surfaces open until now.
    pub fn shows(&mut self, before: &[Layer]) {
        let world = &self.world;
        let open = |id: &LayerId| world.layers.iter().any(|layer| layer.id == *id);
        self.focus
            .retain(|(layer, field)| open(layer) && world.field(*field).is_some());
        for layer in &world.layers {
            let new = !before.iter().any(|old| old.id == layer.id);
            let has = self.focus.iter().any(|(id, _)| *id == layer.id);
            if let Some(start) = layer.start.filter(|_| new && !has) {
                self.focus.push((layer.id, start));
            }
        }
    }

    pub fn focus(&mut self, field: FieldId) {
        let has = |layer: &&Layer| layer.fields.iter().any(|one| one.id == field);
        if let Some(layer) = self.world.layers.iter().find(has).map(|layer| layer.id) {
            self.focus.retain(|(id, _)| *id != layer);
            self.focus.push((layer, field));
        }
    }
    pub fn blur(&mut self) {
        if let Some(top) = self.world.layers.last().map(|layer| layer.id) {
            self.focus.retain(|(id, _)| *id != top);
        }
    }

    /// Where the cursor is shown.
    pub fn cursor(&self) -> Option<Spot> {
        if let Some(top) = self.world.layers.last() {
            let at = self.focus.iter().find(|(id, _)| *id == top.id);
            return at.map(|(_, field)| Spot::Field(field.0));
        }
        match self.world.dest {
            Dest::Gone => None,
            Dest::Expected(asked) => Some(Spot::Asked(asked as u16)),
            Dest::Pending(Term(term)) | Dest::Live(Term(term)) => Some(Spot::Term(term)),
        }
    }

    /// Whether something typed for `spot` can still arrive there. `World` has
    /// the same question for the core, and that answer is what is judged.
    pub fn exists(&self, spot: Spot) -> bool {
        let world = &self.world;
        match spot {
            Spot::Term(term) => {
                let term = Term(term);
                [Dest::Pending(term), Dest::Live(term)].contains(&world.dest)
                    || world.reach.contains(&term)
            }
            Spot::Asked(asked) => {
                let asked = u64::from(asked);
                world.dest == Dest::Expected(asked) || world.waits.contains(&asked)
            }
            Spot::Field(field) => {
                let mut fields = world.layers.iter().flat_map(|layer| &layer.fields);
                fields.any(|one| one.id == FieldId(field))
            }
        }
    }
    /// Whether a field does not take every letter.
    pub fn is_picky(&self, spot: Spot) -> bool {
        let mut fields = self.world.layers.iter().flat_map(|layer| &layer.fields);
        fields.any(|one| {
            spot == Spot::Field(one.id.0) && (one.accept == Accept::Digits || !one.enabled)
        })
    }
    /// Whether a terminal takes input at once.
    pub fn takes_now(&self, spot: Spot) -> bool {
        match spot {
            Spot::Term(term) => self.world.dest != Dest::Pending(Term(term)) && self.exists(spot),
            Spot::Asked(_) => false,
            Spot::Field(_) => true,
        }
    }
}
