//! What one entry of a trace can say. Every type here is a number with a cap
//! or a name from a fixed list, and all of them are `Copy`: there is no
//! place for a character or a string.
use crate::{
    effect::{Effect, Item, Why},
    key::Mods,
    world::Options,
};

/// The entries a trace keeps.
pub const ENTRIES: usize = 512;

/// How many, or how far. More than `MOST` is `MOST`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Count(u16);

impl Count {
    pub const MOST: usize = 999;
    pub fn new(count: usize) -> Self {
        Self(u16::try_from(count.min(Self::MOST)).unwrap_or(u16::MAX))
    }
    pub fn get(self) -> usize {
        usize::from(self.0)
    }
}

/// Names a terminal, a request, a surface, a field or a paste by the order in
/// which it first appeared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u16);

/// The time since the entry before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gap {
    /// Less than a millisecond.
    #[default]
    None,
    Under20,
    Under100,
    Under500,
    Longer,
}

impl Gap {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Under20,
        Self::Under100,
        Self::Under500,
        Self::Longer,
    ];
    pub(crate) fn of(millis: u128) -> Self {
        match millis {
            0 => Self::None,
            1..20 => Self::Under20,
            20..100 => Self::Under100,
            100..500 => Self::Under500,
            _ => Self::Longer,
        }
    }
}

/// What kind of key was pressed. The names of keys that edit are no secret;
/// of a key that types only its class is kept. With Command or Control the
/// core tells five letters from the others, and they are kept for what they
/// do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Letter,
    Digit,
    /// Punctuation and symbols.
    Sign,
    Space,
    /// A sign that some layout holds back for an accent.
    Accent,
    /// It typed nothing yet: the layout holds it back. It is named for its
    /// accent.
    Dead,
    /// The same on a letter whose accent is known, as Option-e.
    DeadLetter,
    /// It typed nothing, and nobody can say what its accent looks like.
    Silent,
    Return,
    Escape,
    /// Delete, as an Apple keyboard has it.
    Delete,
    /// Delete to the right.
    Forward,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Function,
    /// Control-C or Control-D.
    Stop,
    /// Command-A, -C, -X and -V.
    All,
    Copy,
    Cut,
    Paste,
    Other,
}

impl Class {
    pub const ALL: [Self; 26] = [
        Self::Letter,
        Self::Digit,
        Self::Sign,
        Self::Space,
        Self::Accent,
        Self::Dead,
        Self::DeadLetter,
        Self::Silent,
        Self::Return,
        Self::Escape,
        Self::Delete,
        Self::Forward,
        Self::Tab,
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::Home,
        Self::End,
        Self::Function,
        Self::Stop,
        Self::All,
        Self::Copy,
        Self::Cut,
        Self::Paste,
        Self::Other,
    ];
    /// It types a character that only the class is known of.
    pub fn types(self) -> bool {
        matches!(
            self,
            Self::Letter | Self::Digit | Self::Sign | Self::Space | Self::Accent
        )
    }
}

/// Which press a call is about, told by what the core holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Which {
    /// No key of that name is held.
    #[default]
    New,
    /// The key at this place of the core's list of held keys.
    Held(Count),
    /// The key at this place among those that wait.
    Late(Count),
}

/// What a key event says its key types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Types {
    Nothing,
    /// What the key is named by.
    Itself,
    /// Something else, of so many characters: a letter with an accent on it,
    /// or a symbol.
    Other(Count),
    /// The accent that waits: the dead key a second time.
    Accent,
    /// The accent that waits, and what the key types behind it.
    Behind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub class: Class,
    pub mods: Mods,
    pub types: Types,
    pub which: Which,
}

/// What kind of characters a text holds, as far as the core or UIKit treats
/// them differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Script {
    Latin,
    Digit,
    Kana,
    Han,
    /// It ends in a Korean syllable.
    Hangul,
    /// Two UTF-16 units each, as an emoji.
    Pair,
    /// One of them is a control character.
    Control,
    /// Digits and others: a field for digits takes a part of it.
    Mixed,
    /// The thin spaces that Pinyin draws between syllables. The core leaves
    /// them out of what it sends.
    Gap,
    Other,
}

impl Script {
    pub const ALL: [Self; 10] = [
        Self::Latin,
        Self::Digit,
        Self::Kana,
        Self::Han,
        Self::Hangul,
        Self::Pair,
        Self::Control,
        Self::Mixed,
        Self::Gap,
        Self::Other,
    ];
}

/// A text that is there when a callback comes. All but the last one are what
/// the core holds, so all that a decision of the core can compare with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Held {
    /// What is marked in the document UIKit works on.
    Marked,
    /// What UIKit still has marked and is over here. It puts that in front.
    Over,
    /// What was marked behind the text inserted last.
    Rest,
    /// On a Mac: the accent of the dead key UIKit was given first. A text
    /// begins with it.
    Accent,
    /// The part of a Korean word the program has, from the caret on.
    Given,
    /// All that is marked, without the gaps between syllables.
    Bare,
    /// What is marked, but for the gaps between syllables, and shorter: a
    /// Delete. The gaps move, and are not counted.
    Shorter,
    /// The jamo that UIKit took back, and more of them are to come. The count
    /// is in jamo.
    Took,
    /// The composition UIKit spoke of last, which the core has forgotten:
    /// for the core this text is new, and for a person it is not.
    Old,
}

impl Held {
    pub const ALL: [Self; 9] = [
        Self::Marked,
        Self::Over,
        Self::Rest,
        Self::Accent,
        Self::Given,
        Self::Bare,
        Self::Shorter,
        Self::Took,
        Self::Old,
    ];
}

/// A part of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    /// The first characters of something the core holds, gaps not counted.
    Same(Held, Count),
    /// Characters that nothing it holds has there.
    New(Script, Count),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum End {
    #[default]
    Plain,
    Newline,
    /// `\r`, as UIKit ends an accent with Return.
    Return,
}

/// The structure of a text: what of it was there before, and how much is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Said {
    pub pieces: [Option<Piece>; Said::PIECES],
    pub end: End,
}

impl Said {
    /// An old text, an accent, and what is there; then letters, gaps and
    /// letters that are new.
    pub const PIECES: usize = 6;
    /// The new characters of one text that are counted.
    pub const LONGEST: usize = 99;
    pub fn is_empty(&self) -> bool {
        self.pieces[0].is_none() && self.end == End::Plain
    }
    /// It repeats something the core holds, and nothing else.
    pub fn is_old(&self) -> bool {
        let mut pieces = self.pieces.iter().flatten();
        self.pieces[0].is_some() && pieces.all(|piece| matches!(piece, Piece::Same(..)))
    }
}

/// The range of the document a callback names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Span {
    #[default]
    None,
    /// All that is marked.
    Marked,
    /// So many UTF-16 units before the caret.
    Back(Count),
    /// Start and length.
    At(Count, Count),
}

/// `world::Dest` with numbers for names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cursor {
    #[default]
    Gone,
    Expected(Id),
    Pending(Id),
    Live(Id),
}

/// One call of the app, or one change of what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Word {
    // What `World` holds now and did not before. `Sync` ends the change.
    Dest(Cursor),
    /// The surfaces from this one on are gone; the open ones follow.
    Layers(Count),
    /// An open surface and the field that has its cursor from the start.
    Layer(Id, Option<Id>),
    /// A field of that surface.
    Field {
        id: Id,
        digits: bool,
        enabled: bool,
    },
    /// A request and the terminal it led to.
    Answer(Id, Id),
    /// Whether the host still owes the answer to a request.
    Waits(Id, bool),
    /// Whether a terminal out of view can be sent to.
    Reach(Id, bool),
    Options(Options),
    Sync,

    // Keys.
    Down(Key),
    Again(Key),
    Release(Which),
    /// `Core::tap`: a key of the key band.
    Tap(Key),
    /// `Core::ime_press`; whether Option was down.
    ImePress(bool),
    Latch(Mods),
    ClearLatch,
    /// `Core::keep_syllables`: how many of a Korean word can be read back.
    Keeps(Count),

    // UIKit's text system.
    Insert(Span, Said),
    /// Range, text, and the start and length of the selection in the text.
    Mark(Span, Said, Option<(Count, Count)>),
    Unmark,
    /// `Core::select`: UIKit moves its caret.
    Select(Span),
    /// `Core::observe`: first responder, and hardware keys down.
    See(bool, Count),
    /// `Core::source_changes`, which ended a dead key.
    Source,
    Inactive,
    // The block of `Effect::AskQuiet`, in this order. The answer of the first
    // and the last is whether the app tells UIKit that the text changed.
    Drains,
    Quiet,
    Tells,

    // The app's own.
    Focus(Id),
    /// A paste; whether it was ready at once.
    Paste(Id, bool),
    PasteReady(Id),
    PasteFailed(Id),
    PasteText(Id, Said),
    /// `Core::set_text`.
    Fill(Id, Said),
    /// `Core::select_in`: the app moves the caret of a field. Start and
    /// length.
    SelectIn(Id, Count, Count),
    /// No call: the composition UIKit spoke of last before the trace begins.
    Before(Said),

    /// So many entries did not fit here.
    Lost(Count),
}

/// What the app's shortcuts made of a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Routed {
    Type,
    Run,
    /// A command that runs again with each repeat.
    RunAgain,
    Swallow,
}

/// What the app's shortcuts said while a call ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Routes {
    /// A chord waited for its next key when the call began.
    pub armed: bool,
    /// Each answer, and whether a chord waited after it.
    pub answers: [Option<(Routed, bool)>; Routes::MOST],
}

impl Routes {
    pub const MOST: usize = 8;
    /// Nothing a call without shortcuts would not say.
    pub(crate) fn is_plain(&self) -> bool {
        let plain = |answer: &(Routed, bool)| *answer == (Routed::Type, false);
        !self.armed && self.answers.iter().flatten().all(plain)
    }
}

/// Where something arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Spot {
    Term(Id),
    /// A field; what arrived there is not counted.
    Field(Id),
}

/// What left the core with a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Went {
    pub to: Spot,
    /// Characters of text.
    pub letters: Count,
    /// Keys, releases and pastes.
    pub keys: Count,
    /// Another place got something too.
    pub more: bool,
}

/// What came out of the core with a call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Outcome {
    pub went: Option<Went>,
    /// The first reason, if something was refused.
    pub refused: Option<Why>,
    /// It asked for the block on the main queue.
    pub asks: bool,
}

impl Outcome {
    /// `spot` names the place an effect puts something in.
    pub fn of<T, C>(
        out: &[Effect<T, C>],
        mut spot: impl FnMut(&Effect<T, C>) -> Option<Spot>,
    ) -> Self {
        let mut all = Self::default();
        for effect in out {
            match effect {
                Effect::Refused(why) => {
                    all.refused.get_or_insert(*why);
                }
                Effect::AskQuiet => all.asks = true,
                effect => {
                    if let Some(spot) = spot(effect) {
                        all.add(spot, effect);
                    }
                }
            }
        }
        all
    }

    fn add<T, C>(&mut self, to: Spot, effect: &Effect<T, C>) {
        let went = self.went.get_or_insert(Went {
            to,
            letters: Count::default(),
            keys: Count::default(),
            more: false,
        });
        match effect {
            _ if went.to != to => went.more = true,
            Effect::Send(_, Item::Text(text)) => {
                went.letters = Count::new(went.letters.get() + text.chars().count());
            }
            Effect::Send(..) => went.keys = Count::new(went.keys.get() + 1),
            _ => {}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub gap: Gap,
    pub word: Word,
    pub routes: Routes,
    /// What the core answered: it took the key, UIKit is to have the press
    /// first, the app is to tell UIKit, the paste has its place.
    pub answer: Option<bool>,
    pub outcome: Outcome,
}

impl From<Word> for Entry {
    fn from(word: Word) -> Self {
        Self {
            gap: Gap::None,
            word,
            routes: Routes::default(),
            answer: None,
            outcome: Outcome::default(),
        }
    }
}
