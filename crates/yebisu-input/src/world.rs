//! What the app shows, told to the core as one value. The place that shows
//! the cursor is a function of it; nothing else decides that place.
use crate::key::Mods;

/// An open surface: a sheet, a bar, a palette, a field over a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerId(pub u16);

/// A text field of a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldId(pub u16);

/// What a field takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Accept {
    /// Any text without control characters.
    #[default]
    Line,
    Digits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Field {
    pub id: FieldId,
    pub accept: Accept,
    /// The most UTF-8 bytes it holds, a composition not counted.
    pub limit: usize,
    /// False while the app must not have the text changed, such as during a
    /// job that reads it. The field keeps its cursor place.
    pub enabled: bool,
}

impl Field {
    pub const fn line(id: FieldId, limit: usize) -> Self {
        Self {
            id,
            accept: Accept::Line,
            limit,
            enabled: true,
        }
    }
}

/// An open surface and its fields. The last one in `World::layers` is on top
/// and owns the keyboard.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Layer {
    pub id: LayerId,
    pub fields: Vec<Field>,
    /// The field that has the cursor when the surface opens. `None` waits
    /// for a tap on one.
    pub start: Option<FieldId>,
}

impl Layer {
    /// A surface with one field that has the cursor from the start.
    pub fn with_field(id: LayerId, field: Field) -> Self {
        Self {
            id,
            start: Some(field.id),
            fields: vec![field],
        }
    }
    /// A surface that takes keys (Escape, its shortcuts) and no text.
    pub fn without_text(id: LayerId) -> Self {
        Self {
            id,
            fields: Vec::new(),
            start: None,
        }
    }
}

/// The terminal under every surface.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dest<T> {
    /// No terminal shows a cursor: not connected, no pane, window too small.
    #[default]
    Gone,
    /// The user asked for another terminal and the host has not answered.
    /// The number names the request; what is typed now is for its answer.
    Expected(u64),
    /// The terminal is known and may not be sent to yet: its frame or its
    /// size is on the way.
    Pending(T),
    Live(T),
}

/// When the text of a press that UIKit got comes (docs/uikit-facts.md).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Arrival {
    /// On an iPad: some time after the press, and after blocks the press put
    /// on the main queue. UIKit has to be made to deliver
    /// (`Core::drains`).
    #[default]
    AnyTime,
    /// In an iPad app on a Mac: from the next block on the main queue.
    NextTurn,
}

/// What the app did in the block that `Effect::AskQuiet` asked for, before it
/// calls `Core::quiet`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quiet {
    /// Nothing: `Core::drains` said no.
    Ran,
    /// It told UIKit that the text changed, on a Mac: UIKit had delivered
    /// what was pressed before `AskQuiet`, and forgets its composition.
    Told,
    /// The same on an iPad, where UIKit delivers all it has as it is told.
    Delivered,
}

/// Settings that change what a press means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Options {
    /// Option is Alt, not a way to type symbols.
    pub option_is_alt: bool,
    /// Command is sent as Control where no app shortcut takes it.
    pub command_is_control: bool,
    /// The program wants releases and repeats.
    pub report_all: bool,
    pub arrival: Arrival,
}

/// Everything the core needs to know about the app.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct World<T> {
    /// Open surfaces, the top one last.
    pub layers: Vec<Layer>,
    pub dest: Dest<T>,
    /// Requests answered since the last `sync`, with the terminal each led
    /// to, whatever shows the cursor now.
    pub answers: Vec<(u64, T)>,
    /// Requests before the one `dest` waits for that the host still owes an
    /// answer. One that is in neither list has failed.
    pub waits: Vec<u64>,
    /// Terminals that do not show the cursor and can still be sent to.
    pub reach: Vec<T>,
    pub options: Options,
}

impl<T> Default for World<T> {
    fn default() -> Self {
        Self {
            layers: Vec::new(),
            dest: Dest::Gone,
            answers: Vec::new(),
            waits: Vec::new(),
            reach: Vec::new(),
            options: Options::default(),
        }
    }
}

impl<T: Clone + PartialEq> World<T> {
    pub fn field(&self, id: FieldId) -> Option<&Field> {
        self.layers
            .iter()
            .flat_map(|layer| &layer.fields)
            .find(|field| field.id == id)
    }
    /// Whether request `asked` can still be answered.
    pub(crate) fn expects(&self, asked: u64) -> bool {
        matches!(self.dest, Dest::Expected(now) if now == asked) || self.waits.contains(&asked)
    }
    /// Whether input can still be handed to `target`.
    pub fn reaches(&self, target: &T) -> bool {
        matches!(&self.dest, Dest::Pending(live) | Dest::Live(live) if live == target)
            || self.reach.contains(target)
    }
}

/// A terminal by name, or by the request that will name it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Slot<T> {
    Known(T),
    Expected(u64),
}

/// The place that shows the cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Place<T> {
    Terminal(Slot<T>),
    Field(FieldId),
    /// No cursor is shown.
    #[default]
    Nowhere,
}

impl<T> Place<T> {
    pub fn is_text(&self) -> bool {
        !matches!(self, Self::Nowhere)
    }
    pub fn kind(&self) -> Where {
        match self {
            Self::Terminal(_) => Where::Terminal,
            Self::Field(id) => Where::Field(*id),
            Self::Nowhere => Where::Nowhere,
        }
    }
}

/// `Place` without the terminal's name, for the keymap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Where {
    Terminal,
    Field(FieldId),
    Nowhere,
}

/// The modifiers latched on the key band and what they wait for.
pub type Latch = Mods;
