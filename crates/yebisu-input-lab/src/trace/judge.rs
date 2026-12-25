//! Whether every letter arrives once, in the place it was pressed in, in
//! order.
//!
//! A trace says less than the lab's own specification (`ghost`) knows. Of a
//! key the app took, the place and the moment are certain. Of a text from
//! UIKit it is only certain that it was typed since UIKit was last quiet, so
//! any place shown since then may be the right one. What a person or an
//! input source takes back need not arrive. The judge says that something is
//! wrong only where none of this explains it.
use yebisu_input::{
    Arrival, Core, Effect, FieldId, Item, Mods, Phase, Stroke, Why,
    trace::word::{Class, Id, Key, Types, Word},
};

use super::{
    alphabet::Alphabet,
    play::is_whole,
    stage::{Spot, Stage, Term},
};

mod accent;
mod fields;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    /// The core does not have it any more, and nobody got it.
    Lost,
    /// It arrived a second time.
    Doubled,
    /// It arrived in another place.
    Misrouted,
    /// Something typed after it in the same place arrived before.
    Overtaken,
    /// It was refused although its place is there.
    Refused,
    /// The core keeps it, and there is nothing it could wait for.
    Kept,
    /// Its key was held as the place changed, and it goes on in the new one.
    GoesOn,
}

impl Fault {
    pub const fn says(self) -> &'static str {
        match self {
            Self::Lost => "is lost",
            Self::Doubled => "arrived twice",
            Self::Misrouted => "arrived in another place",
            Self::Overtaken => "was overtaken",
            Self::Refused => "was refused, and its place is there to take it",
            Self::Kept => "is kept, and nothing is left to wait for",
            Self::GoesOn => "goes on, and the place it was pressed in was left",
        }
    }
}

/// The first thing that went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    /// The number of the call.
    pub call: usize,
    pub fault: Fault,
    /// The made-up name of the letter, or the name of the key.
    pub letter: String,
    /// The call it was pressed or said in, and the places it was meant for.
    pub typed: usize,
    pub places: Vec<Spot>,
}

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let places: Vec<_> = self.places.iter().map(Spot::to_string).collect();
        let (letter, call) = (&self.letter, self.typed);
        let (places, fault) = (places.join(" or "), self.fault.says());
        if self.places.is_empty() {
            return write!(f, "{letter} of call {call} {fault}");
        }
        write!(f, "{letter}, typed at call {call} for {places}, {fault}")
    }
}

/// What the player made up for a call.
#[derive(Clone, Debug, Default)]
pub struct Spelled {
    pub stroke: Option<Stroke>,
    /// The key that went up.
    pub released: Option<String>,
    pub text: Option<String>,
    /// The letters of `text` that did not exist before.
    pub new: Vec<char>,
    /// What stood in the range a callback names.
    pub replaced: String,
    /// A press that goes down now is for the composition.
    pub composes: bool,
    /// The requests the host answered, and the terminals they led to.
    pub answers: Vec<(u64, Term)>,
}

/// A call that was made, and what came of it.
pub struct Call<'c> {
    pub at: usize,
    pub word: &'c Word,
    pub spelled: &'c Spelled,
    pub answer: Option<bool>,
    /// A chord of the app waited for its next key.
    pub armed: bool,
    /// The keys that the app's shortcuts took.
    pub took: &'c [Stroke],
    pub out: &'c [Effect<Term, ()>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// On its way.
    Way,
    Arrived(Spot),
    /// Its place is gone, or somebody took it back.
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    Letter(char),
    /// A key that types nothing, by name.
    Key(String),
}

#[derive(Clone, Debug)]
struct Token {
    what: What,
    /// Where it may arrive.
    spots: Vec<Spot>,
    /// It was pressed in one of these calls, or between them.
    first: usize,
    last: usize,
    state: State,
    /// It has to arrive.
    must: bool,
    /// UIKit said it.
    said: bool,
    /// It is no text, so the core does not show whether it has it.
    chord: bool,
    /// How often more it may arrive.
    again: usize,
}

/// A key that is down.
#[derive(Clone, Debug)]
struct Down {
    key: String,
    /// Where it was pressed.
    spot: Option<Spot>,
    typed: String,
}

/// A field after the last call.
#[derive(Clone, Debug)]
struct Shown {
    id: FieldId,
    text: String,
    /// Some of it is selected: typing replaces that.
    selected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Judge {
    tokens: Vec<Token>,
    /// The places shown since UIKit was quiet, `None` for no cursor.
    window: Vec<Option<Spot>>,
    since: usize,
    /// It was given a press or said something since.
    busy: bool,
    /// Presses it was given and whose text did not come yet.
    pending: usize,
    /// What it has marked, as it said last.
    marked: Vec<char>,
    /// The app tells UIKit in this block, and it delivers all it has.
    drained: bool,
    /// Escape, Delete or Control-C can take back what it still says.
    taken_back: bool,
    /// A key was down when its place was left: UIKit can repeat it for
    /// nobody.
    carried: bool,
    keys_down: usize,
    /// A key went down and the app did not get it yet.
    pressed: bool,
    /// One went down in a composition, and nobody was asked about it yet.
    unasked: bool,
    down: Vec<Down>,
    /// The places shown since the last key went down. On a Mac herdr-uikit
    /// keeps a Control chord behind typed text, so the app gets it later.
    chord: Vec<Option<Spot>>,
    /// Tab was pressed and can still move the cursor to another field.
    tabs: bool,
    /// The accent of a dead key that waits for the next key. UIKit never saw
    /// it: the core has it.
    accent: Option<char>,
    /// The keyboard still puts one on its next letter, or UIKit does on a Mac.
    dead: bool,
    /// A modifier of the key band is for the next key.
    latched: bool,
    /// What this press must not bring to a terminal: its place was left, or
    /// it is no terminal.
    barred: Option<(What, Fault)>,
    /// The core waits for its block on the main queue.
    asked: bool,
    /// In the last block a key that waited opened or closed something. The
    /// keys behind it are for the place that follows.
    moving: bool,
    pastes: Vec<u16>,
    fields: Vec<Shown>,
    /// Fields whose caret moved, and whose text was edited.
    moved: Vec<FieldId>,
    edited: Vec<FieldId>,
    /// What something typed later passed in this call.
    passed: Vec<Token>,
    wrong: Option<(usize, Fault, Token)>,
}

impl Judge {
    /// The state a trace begins with is not judged.
    pub fn begin(&mut self) {
        self.tokens.clear();
        self.wrong = None;
    }

    pub fn wrong(&self, letters: &Alphabet) -> Option<Wrong> {
        self.wrong.as_ref().map(|(call, fault, token)| Wrong {
            call: *call,
            fault: *fault,
            letter: name(token, letters),
            typed: token.last,
            places: token.spots.clone(),
        })
    }

    pub fn waiting(&self, letters: &Alphabet) -> Vec<String> {
        let waits = |token: &&Token| token.must && token.state == State::Way;
        self.tokens
            .iter()
            .filter(waits)
            .map(|token| {
                let spots: Vec<_> = token.spots.iter().map(Spot::to_string).collect();
                let (name, call) = (name(token, letters), token.last);
                format!("{name} of call {call} for {}", spots.join(" or "))
            })
            .collect()
    }

    pub fn on_their_way(&self) -> String {
        let letters = self.tokens.iter().filter_map(|token| match token.what {
            What::Letter(char) if token.state == State::Way => Some(char),
            _ => None,
        });
        letters.collect()
    }

    fn fault(&mut self, call: usize, fault: Fault, token: Token) {
        self.wrong.get_or_insert((call, fault, token));
    }

    pub fn after(&mut self, call: &Call, stage: &mut Stage, core: &Core<Term>) {
        self.barred = None;
        for (asked, term) in &call.spelled.answers {
            self.answered(*asked as u16, *term);
        }
        let tab = |key: &Key| key.class == Class::Tab;
        self.tabs |= matches!(call.word, Word::Down(key) | Word::Tap(key) if tab(key));
        if let yebisu_input::Place::Field(field) = core.place()
            && self.tabs
        {
            stage.focus(*field);
        }
        self.tabs &= !core.is_idle();
        self.look(call, stage);
        self.press(call, stage, core);
        self.say(call);
        self.app(call);
        for stroke in call.took {
            let text = stroke.text.as_deref().unwrap_or(&stroke.key);
            let is = |what: &What| match what {
                What::Letter(char) => text.contains(*char),
                What::Key(key) => *key == stroke.key,
            };
            let waits = |token: &&mut Token| is(&token.what) && token.state == State::Way;
            if let Some(token) = self.tokens.iter_mut().rev().find(waits) {
                token.state = State::Over;
            }
        }
        self.arrivals(call, stage, core);
        self.check(call, stage, core);
        self.latched = !core.latch().is_empty();
        if !core.accent_waits() {
            self.accent = None;
        }
    }

    /// The letter `char` stands for now. Digits and signs are few, so one can
    /// have stood for another before.
    fn letter(&mut self, char: char) -> Option<&mut Token> {
        let tokens = self.tokens.iter_mut().rev();
        tokens
            .into_iter()
            .find(|token| token.what == What::Letter(char))
    }

    fn answered(&mut self, asked: u16, Term(term): Term) {
        let spots = self.tokens.iter_mut().flat_map(|token| &mut token.spots);
        let down = self.down.iter_mut().filter_map(|down| down.spot.as_mut());
        let shown = self.window.iter_mut().chain(&mut self.chord).flatten();
        for spot in spots.chain(shown).chain(down) {
            if *spot == Spot::Asked(asked) {
                *spot = Spot::Term(term);
            }
        }
    }

    /// Follows the cursor.
    fn look(&mut self, call: &Call, stage: &Stage) {
        if std::mem::take(&mut self.unasked)
            && !matches!(call.word, Word::Down(_) | Word::ImePress(_))
        {
            // UIKit has it.
            self.busy = true;
            self.pending += 1;
        }
        let cursor = stage.cursor();
        if self.window.last() != Some(&cursor) {
            // A key that UIKit has can always bring more.
            if !self.busy && self.keys_down == 0 {
                self.window.clear();
                self.since = call.at;
            }
            self.window.push(cursor);
            self.chord.push(cursor);
            let behind = |token: &&mut Token| token.state == State::Way && !token.said;
            if self.moving {
                for token in self.tokens.iter_mut().filter(behind) {
                    token.spots.extend(cursor);
                    let types = !token.chord && matches!(token.what, What::Letter(_));
                    token.must &= match cursor {
                        Some(Spot::Field(_)) => types,
                        Some(_) => true,
                        None => false,
                    };
                }
                if let Some(Spot::Field(field)) = cursor {
                    // Any of them can be one that edits.
                    note(&mut self.moved, FieldId(field), true);
                    note(&mut self.edited, FieldId(field), true);
                }
            }
            self.carried |= self.keys_down > 0;
        }
        // A place that is gone stays so, even if one of its name comes back.
        for spot in self.window.iter_mut().chain(&mut self.chord) {
            *spot = spot.filter(|spot| stage.exists(*spot));
        }
        for token in &mut self.tokens {
            let there = token.spots.iter().filter(|spot| stage.exists(**spot));
            let there = there.count();
            // Of two places one is gone: it may be the one it was for.
            token.must &= there == token.spots.len();
            // One that had none can still get one from the key before it.
            if token.state == State::Way && there == 0 && !token.spots.is_empty() {
                token.state = State::Over;
            }
        }
        match call.word {
            Word::See(responder, keys) => {
                if keys.get() > self.keys_down {
                    // Unless the app is asked about it next.
                    self.unasked = call.spelled.composes;
                    self.pressed = true;
                    self.chord = vec![cursor];
                }
                self.keys_down = keys.get();
                if self.keys_down == 0 {
                    self.down.clear();
                }
                if !responder {
                    self.marked.clear();
                }
            }
            Word::Inactive => {
                self.keys_down = 0;
                self.down.clear();
            }
            Word::Release(_) => {
                let up = call.spelled.released.as_deref();
                self.down.retain(|down| Some(down.key.as_str()) != up);
            }
            Word::Drains => self.drained = call.answer == Some(true),
            Word::Quiet => {
                let moves = |effect: &Effect<Term, ()>| {
                    use yebisu_input::FieldEvent::{Cancel, Submit};
                    matches!(
                        effect,
                        Effect::Run(..) | Effect::Field(_, Submit(_) | Cancel)
                    )
                };
                self.moving = call.out.iter().any(moves);
                if !self.moving && !call.took.is_empty() {
                    // A shortcut that comes too late. The keys behind it were
                    // for the place that it would have led to.
                    for token in self.tokens.iter_mut().filter(|token| !token.said) {
                        token.must = false;
                    }
                }
                self.quiet(call, stage);
            }
            // It starts anew. What it had marked is over.
            Word::Tells if call.answer == Some(true) => {
                self.marked.clear();
                if self.pending == 0 {
                    self.was_quiet(call, stage);
                }
            }
            _ => {}
        }
    }

    fn quiet(&mut self, call: &Call, stage: &Stage) {
        self.asked = false;
        let mac = stage.world.options.arrival == Arrival::NextTurn;
        if !std::mem::take(&mut self.drained) || (mac && self.pending > 0) {
            // On a Mac what was pressed since the block was asked for is
            // still on its way.
            return;
        }
        // All that was pressed before has come. What is marked still can end
        // with a text of its own, which was typed until now.
        self.pending = 0;
        if self.marked.is_empty() {
            self.was_quiet(call, stage);
        }
    }

    /// UIKit has nothing: what it says from now on was typed from now on.
    fn was_quiet(&mut self, call: &Call, stage: &Stage) {
        self.busy = false;
        self.taken_back = false;
        self.dead &= self.accent.is_some() || stage.world.options.arrival == Arrival::AnyTime;
        self.window = vec![stage.cursor()];
        self.since = call.at;
        self.carried &= self.keys_down > 0;
    }

    fn token(&mut self, what: What, spots: Vec<Spot>, call: usize, must: bool) {
        self.tokens.push(Token {
            what,
            must: must && !spots.is_empty(),
            spots,
            first: call,
            last: call,
            state: State::Way,
            said: false,
            chord: false,
            again: 0,
        });
    }

    /// A letter UIKit brought: it was pressed at some time since it was quiet.
    fn said(&mut self, char: char, spots: Vec<Spot>, call: usize, must: bool) {
        let first = self.since;
        self.token(What::Letter(char), spots, call, must);
        if let Some(token) = self.tokens.last_mut() {
            token.said = true;
            token.first = first;
        }
    }

    fn press(&mut self, call: &Call, stage: &Stage, core: &Core<Term>) {
        let (key, again) = match call.word {
            Word::Down(key) | Word::Tap(key) => (key, false),
            Word::Again(key) => (key, true),
            Word::ImePress(_) if call.answer == Some(true) => {
                self.pressed = false;
                self.dead = false;
                self.busy = true;
                self.pending += 1;
                return;
            }
            _ => return,
        };
        let Some(stroke) = &call.spelled.stroke else {
            return;
        };
        let field = match stage.cursor() {
            Some(Spot::Field(field)) => Some(FieldId(field)),
            _ => None,
        };
        if let Some(field) = field.filter(|_| !key.class.types()) {
            let moves = !matches!(key.class, Class::Return | Class::Escape | Class::Tab);
            note(&mut self.moved, field, moves);
            let edits = matches!(key.class, Class::Delete | Class::Forward | Class::Cut);
            note(&mut self.edited, field, edits);
        }
        let mac = stage.world.options.arrival == Arrival::NextTurn;
        let down = matches!(call.word, Word::Down(_));
        // UIKit makes some of its own, of a press it was given before.
        let own = !mac && down && !self.pressed && key.mods.is_empty() && !key.class.types();
        let stroke = if again {
            stroke.clone()
        } else {
            match self.follow_accent(key, stroke, stage) {
                Some(stroke) => stroke,
                None => return,
            }
        };
        let twice = key.types == Types::Accent;
        let dead = matches!(key.class, Class::Dead | Class::DeadLetter | Class::Silent);
        if !mac && (dead || twice) && down && self.opens_accent(call, stage, core) {
            return;
        }
        let uikits = key.class == Class::Delete && call.answer == Some(false);
        if matches!(
            key.class,
            Class::Escape | Class::Delete | Class::Stop | Class::Return
        ) && (self.busy || uikits || !self.marked.is_empty())
        {
            self.taken_back = true;
            for token in self.tokens.iter_mut().filter(|token| token.said) {
                token.must = false;
            }
        }
        if call.answer == Some(false) {
            // UIKit types it.
            self.dead |= mac && stroke.may_be_dead();
            self.busy = true;
            self.pending += 1;
            return;
        }
        let late = mac && !again && key.mods.has(Mods::CONTROL);
        let shown = if late {
            std::mem::take(&mut self.chord)
        } else if own {
            self.window.clone()
        } else {
            vec![stage.cursor()]
        };
        let spots: Vec<Spot> = shown.iter().flatten().copied().collect();
        // The key after a prefix means nothing once its place is left.
        let own = own && shown.len() > 1;
        let sure = !shown.contains(&None) && !call.armed && !own;
        let name = stroke.key.chars().next().filter(|_| {
            matches!(
                key.class,
                Class::Letter
                    | Class::Digit
                    | Class::Sign
                    | Class::Accent
                    | Class::Dead
                    | Class::DeadLetter
            )
        });
        let text = stroke.text.clone().filter(|_| key.class.types());
        let typed: Vec<char> = text.as_deref().unwrap_or_default().chars().collect();
        // A key that types nothing here is known by its name.
        let letters = if typed.is_empty() {
            name.into_iter().collect()
        } else {
            typed.clone()
        };
        let what = |letter: Option<&char>| {
            letter.map_or_else(|| What::Key(stroke.key.clone()), |char| What::Letter(*char))
        };
        let cursor = stage.cursor();
        let pressed = self.down.iter().find(|down| down.key == stroke.key);
        if let Some(down) = pressed.filter(|down| again && down.spot != cursor) {
            let what = what(down.typed.chars().last().or(name).as_ref());
            self.barred = Some((what, Fault::GoesOn));
            return;
        }
        if again {
            // It repeats what its key typed, if it still may.
            let typed = pressed.map(|down| down.typed.clone()).unwrap_or_default();
            for token in &mut self.tokens {
                let same = match &token.what {
                    What::Letter(char) => typed.contains(*char) || name == Some(*char),
                    What::Key(key) => *key == stroke.key,
                };
                if same && token.spots == spots {
                    token.again += 1;
                }
            }
            return;
        }
        if matches!(call.word, Word::Down(_)) {
            self.down.retain(|down| down.key != stroke.key);
            self.down.push(Down {
                key: stroke.key.clone(),
                spot: cursor,
                typed: typed.iter().collect(),
            });
        }
        let options = stage.world.options;
        let command = key.mods.has(Mods::COMMAND) && !options.command_is_control;
        let chord = key.mods.has(Mods::CONTROL) || command || key.mods.has(Mods::FUNCTION);
        if field.is_some() && !own {
            self.barred = Some((what(letters.last()), Fault::Misrouted));
        }
        if command || (field.is_some() && (chord || typed.is_empty())) {
            // A chord or a dead key types nothing in a field.
            return;
        }
        for char in &letters {
            self.token(What::Letter(*char), spots.clone(), call.at, sure);
            if let Some(token) = self.tokens.last_mut() {
                token.chord = typed.is_empty();
            }
        }
        if letters.is_empty() {
            // Before it was quiet UIKit can make a Delete of its own.
            let delete = self.asked && key.class == Class::Delete;
            let quiet = !self.busy && self.marked.is_empty();
            let certain = sure && quiet && !delete && !core.has_open_word();
            self.token(What::Key(stroke.key.clone()), spots, call.at, certain);
        }
    }

    /// UIKit speaks.
    fn say(&mut self, call: &Call) {
        let (span, marks) = match call.word {
            Word::Insert(span, _) => (span, false),
            Word::Mark(span, ..) => (span, true),
            Word::Unmark => {
                self.marked.clear();
                return;
            }
            _ => return,
        };
        let text = call.spelled.text.as_deref().unwrap_or_default();
        let has = |char: &char| text.contains(*char);
        self.busy = true;
        if text.is_empty()
            && let Some(token) = self.accent.and_then(|accent| self.letter(accent))
        {
            // A Delete of the software keyboard takes it back.
            token.must = false;
        }
        // The same text again is typed again if a press can have brought it
        // that brought nothing new. One letter can be the same by chance, or
        // because its key is held.
        let new = call.spelled.new.len();
        let typed = self.pending > new || text.chars().count() <= new + 1;
        self.pending = self.pending.saturating_sub(1);
        let window: Vec<Spot> = self.window.iter().flatten().copied().collect();
        for char in text.chars().filter(|char| !call.spelled.new.contains(char)) {
            let state = self.letter(char).map(|token| token.state);
            // One that is still marked goes on, though its place is gone.
            let goes_on = state == Some(State::Over) && self.marked.contains(&char);
            let again = typed && self.accent != Some(char) && !goes_on;
            if state.is_some_and(|state| state != State::Way) && again {
                self.said(char, window.clone(), call.at, false);
            } else if let Some(state) = state.filter(|_| self.accent != Some(char)) {
                let twice = typed && !self.marked.contains(&char);
                if let Some(token) = self.letter(char) {
                    if state == State::Over {
                        // It is back, or was never gone.
                        token.state = State::Way;
                        token.must = false;
                    }
                    token.again += usize::from(twice);
                }
            }
        }
        // On a Mac an accent and its letter come together, wherever each was
        // pressed. The letter is typed as its key has it then.
        let apart = self.dead && self.window.len() > 1;
        let certain = !self.taken_back && !self.carried && !self.window.contains(&None) && !apart;
        for char in &call.spelled.new {
            self.said(*char, window.clone(), call.at, certain);
        }
        // What was there and is not said again is taken back.
        let gone: Vec<char> = if is_whole(span) {
            self.marked
                .iter()
                .copied()
                .filter(|char| !has(char))
                .collect()
        } else {
            let replaced = call.spelled.replaced.chars();
            replaced.filter(|char| !has(char)).collect()
        };
        for char in gone {
            if let Some(token) = self.letter(char) {
                token.must = false;
                if token.state == State::Way {
                    token.state = State::Over;
                }
            }
        }
        if is_whole(span) {
            self.marked.clear();
        }
        if marks {
            self.marked.extend(text.chars());
        }
    }

    /// Nobody typed it, so nobody misses it.
    fn own_text(&mut self, call: &Call, field: u16) {
        for char in call.spelled.text.as_deref().unwrap_or_default().chars() {
            self.token(What::Letter(char), vec![Spot::Field(field)], call.at, false);
            if let Some(token) = self.tokens.last_mut() {
                // Nor is it known when it was asked for.
                token.first = 0;
            }
        }
    }

    /// What the app does with text itself.
    fn app(&mut self, call: &Call) {
        match call.word {
            Word::Paste(Id(paste), false) if call.answer == Some(true) => {
                self.pastes.push(*paste);
            }
            Word::PasteReady(Id(paste)) | Word::PasteFailed(Id(paste)) => {
                self.pastes.retain(|one| one != paste);
            }
            Word::Fill(Id(field), _) => {
                if self.busy {
                    // What UIKit works on goes with the text that was there.
                    self.taken_back = true;
                    for token in self.tokens.iter_mut().filter(|token| token.said) {
                        token.must = false;
                    }
                }
                self.own_text(call, *field);
                note(&mut self.edited, FieldId(*field), true);
                note(&mut self.moved, FieldId(*field), true);
            }
            Word::PasteText(Id(field), _) => {
                self.own_text(call, *field);
                note(&mut self.moved, FieldId(*field), true);
            }
            _ => {}
        }
    }

    fn arrivals(&mut self, call: &Call, stage: &Stage, core: &Core<Term>) {
        for effect in call.out {
            match effect {
                Effect::Send(Term(term), Item::Text(text)) => {
                    for char in text.chars() {
                        self.arrive(call.at, &What::Letter(char), Spot::Term(*term));
                    }
                }
                Effect::Send(Term(term), Item::Key(stroke, phase))
                    if *phase == Phase::Press || self.barred.is_some() =>
                {
                    let text = stroke.text.as_deref().unwrap_or(&stroke.key);
                    // The name of a key that types nothing is a word.
                    let mut chars = text.chars();
                    let letter = chars.next().filter(|_| chars.next().is_none());
                    let letter = letter.map(What::Letter);
                    let known =
                        letter.filter(|what| self.tokens.iter().any(|token| token.what == *what));
                    let what = known.unwrap_or_else(|| What::Key(stroke.key.clone()));
                    self.arrive(call.at, &what, Spot::Term(*term));
                }
                Effect::AskQuiet => self.asked = true,
                _ => {}
            }
        }
        let open = stage.world.layers.iter().flat_map(|layer| &layer.fields);
        let mut fields = Vec::new();
        for field in open {
            let document = core.field(field.id);
            let text = document.map_or("", |document| document.text());
            let old = self.fields.iter().find(|one| one.id == field.id);
            let new = Shown {
                id: field.id,
                text: String::new(),
                selected: false,
            };
            let old = old.cloned().unwrap_or(new);
            self.compare(call, field.id, &old, text);
            fields.push(Shown {
                id: field.id,
                text: text.to_owned(),
                selected: document.is_some_and(|document| !document.selected().is_empty()),
            });
        }
        self.fields = fields;
        let open = |id: &FieldId| stage.exists(Spot::Field(id.0));
        self.moved.retain(open);
        self.edited.retain(open);
    }

    fn arrive(&mut self, call: usize, what: &What, spot: Spot) {
        let fits = |token: &Token| token.spots.contains(&spot);
        let waits = |token: &Token| token.state == State::Way;
        let barred = self.barred.as_ref().filter(|(barred, _)| barred == what);
        if let Some((_, fault)) = barred
            && !matches!(spot, Spot::Field(_))
            && !self
                .tokens
                .iter()
                .any(|one| one.what == *what && waits(one) && fits(one))
        {
            let fault = *fault;
            self.token(what.clone(), Vec::new(), call, false);
            if let Some(token) = self.tokens.pop() {
                self.fault(call, fault, token);
            }
            return;
        }
        let tokens = || self.tokens.iter().enumerate();
        let mut all = tokens().filter(|(_, token)| token.what == *what);
        let found = match what {
            What::Letter(_) => all.next_back(),
            // The key pressed first that fits best.
            What::Key(_) => all.max_by_key(|(at, token)| {
                let more = fits(token) && token.again > 0;
                let fresh = waits(token) && fits(token);
                (fresh, token.must, more, std::cmp::Reverse(*at))
            }),
        };
        let Some(at) = found.map(|(at, _)| at) else {
            // The core made it, or it is the app's own text.
            return;
        };
        let token = &mut self.tokens[at];
        let key = matches!(token.what, What::Key(_));
        let found = token.clone();
        if waits(token) && fits(token) {
            token.state = State::Arrived(spot);
            let before = |other: &&Token| {
                other.must
                    && other.state == State::Way
                    && other.spots == [spot]
                    && other.last < found.first
            };
            let passed = self.tokens.iter().find(before).cloned();
            self.passed.extend(passed);
        } else if fits(token) && token.again > 0 {
            token.again -= 1;
        } else if key && !token.must {
            // A key that ended a composition was not to arrive at all.
        } else if key && token.state != State::Way {
            // UIKit and the core make some of their own.
        } else if fits(token) && token.state == State::Over {
            // Somebody took it back, and it was sent before that was known.
            token.state = State::Arrived(spot);
        } else {
            let fault = if token.state == State::Arrived(spot) {
                Fault::Doubled
            } else {
                Fault::Misrouted
            };
            self.fault(call, fault, found);
        }
    }

    /// Looks for what is gone, and for what stays for no reason.
    fn check(&mut self, call: &Call, stage: &Stage, core: &Core<Term>) {
        let held = core.held_text();
        let open = core.waiting().0;
        let said_no = |why: Why| call.out.contains(&Effect::Refused(why));
        let nothing_left = !self.asked && self.marked.is_empty() && self.pastes.is_empty();
        let idle = core.is_idle();
        let has = |token: &Token| match &token.what {
            What::Letter(char) if !token.chord => held.contains(*char),
            _ => !idle,
        };
        for passed in std::mem::take(&mut self.passed) {
            // One that is refused with this call was not passed.
            let same = |token: &&Token| token.what == passed.what && token.last == passed.last;
            let there = |token: &Token| matches!(token.state, State::Arrived(_)) || has(token);
            if self.tokens.iter().rev().find(same).is_some_and(there) {
                self.fault(call.at, Fault::Overtaken, passed);
            }
        }
        let mut found = None;
        for token in &mut self.tokens {
            if token.state != State::Way {
                continue;
            }
            let has = has(token);
            let fault = if !has {
                token.state = State::Over;
                let edited = |spot: &Spot| matches!(spot, Spot::Field(field) if self.edited.contains(&FieldId(*field)));
                if token.spots.iter().any(edited) {
                    // It came and went in one call.
                    continue;
                }
                let there = said_no(Why::TerminalGone)
                    || said_no(Why::SwitchFailed)
                    || said_no(Why::NoCursor)
                    || said_no(Why::FieldClosed);
                // Every field has room here.
                let picky = |spot: &Spot| stage.is_picky(*spot);
                let picky = matches!(token.what, What::Letter(char) if char.is_control())
                    || token.spots.iter().any(picky);
                if said_no(Why::QueueFull) || (picky && said_no(Why::FieldRefused)) {
                    continue;
                }
                if there || said_no(Why::FieldRefused) {
                    Fault::Refused
                } else {
                    Fault::Lost
                }
            } else {
                let now = token.spots.iter().all(|spot| stage.takes_now(*spot));
                let shown = matches!(&token.what, What::Letter(char)
                    if open.contains(*char) || self.accent == Some(*char));
                if !nothing_left || !now || shown {
                    continue;
                }
                Fault::Kept
            };
            if token.must {
                found.get_or_insert((fault, token.clone()));
            }
        }
        if let Some((fault, token)) = found {
            self.fault(call.at, fault, token);
        }
        // What arrived long ago only matters if it arrives again.
        let old = self.tokens.len().saturating_sub(4096);
        self.tokens.drain(..old);
    }
}

fn note(fields: &mut Vec<FieldId>, field: FieldId, is: bool) {
    if is && !fields.contains(&field) {
        fields.push(field);
    }
}

fn name(token: &Token, letters: &Alphabet) -> String {
    match &token.what {
        What::Letter(char) => letters.name(*char),
        What::Key(key) => key.clone(),
    }
}
