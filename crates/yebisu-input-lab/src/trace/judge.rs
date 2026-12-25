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
    Arrival, Core, Effect, FieldId, Item, Mods, Phase, Quiet, Stroke, Why,
    trace::word::{Class, Id, Word},
};

use super::{
    alphabet::Alphabet,
    play::is_whole,
    stage::{Spot, Stage, Term},
};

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
    /// The requests the host answered, and the terminals they led to.
    pub answers: Vec<(u64, Term)>,
}

/// A call that was made, and what came of it.
pub struct Call<'c> {
    pub at: usize,
    pub word: &'c Word,
    pub spelled: &'c Spelled,
    pub answer: Option<bool>,
    /// What the keys typed that the app's shortcuts took.
    pub took: &'c [char],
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
    /// It said something since `drains`.
    spoke: bool,
    /// Escape, Delete or Control-C can take back what it still says.
    taken_back: bool,
    /// A key was down when its place was left: UIKit can repeat it for
    /// nobody.
    carried: bool,
    keys_down: usize,
    /// The keys that are down, and the place each was pressed in.
    down: Vec<(String, Option<Spot>)>,
    /// What this press must not bring to a terminal: its place was left, or
    /// it is no terminal.
    barred: Option<(What, Fault)>,
    /// The core waits for its block on the main queue.
    asked: bool,
    pastes: Vec<u16>,
    /// The text of each field after the last call.
    fields: Vec<(FieldId, String)>,
    /// Fields whose caret moved, and whose text was edited.
    moved: Vec<FieldId>,
    edited: Vec<FieldId>,
    /// Text was selected before this call: typing replaces it.
    selected: bool,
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
        if let yebisu_input::Place::Field(field) = core.place()
            && matches!(call.word, Word::Down(key) | Word::Tap(key) if key.class == Class::Tab)
        {
            stage.focus(*field);
        }
        self.look(call, stage);
        self.press(call, stage, core);
        self.say(call);
        self.app(call);
        for char in call.took {
            if let Some(token) = self.letter(*char) {
                token.state = State::Over;
            }
        }
        self.arrivals(call, stage, core);
        self.check(call, stage, core);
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
        let down = self.down.iter_mut().filter_map(|(_, spot)| spot.as_mut());
        for spot in spots.chain(self.window.iter_mut().flatten()).chain(down) {
            if *spot == Spot::Asked(asked) {
                *spot = Spot::Term(term);
            }
        }
    }

    /// Follows the cursor.
    fn look(&mut self, call: &Call, stage: &Stage) {
        let cursor = stage.cursor();
        if self.window.last() != Some(&cursor) {
            // A key that UIKit has can always bring more.
            if !self.busy && self.keys_down == 0 {
                self.window.clear();
                self.since = call.at;
            }
            self.window.push(cursor);
            self.carried |= self.keys_down > 0;
        }
        for token in &mut self.tokens {
            let gone = token.spots.iter().all(|spot| !stage.exists(*spot));
            if token.state == State::Way && gone {
                token.state = State::Over;
            }
        }
        match call.word {
            Word::See(responder, keys) => {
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
                self.down.retain(|(key, _)| Some(key.as_str()) != up);
            }
            Word::Drains => self.spoke = false,
            Word::Quiet(did) => self.quiet(call, *did, stage),
            _ => {}
        }
    }

    fn quiet(&mut self, call: &Call, did: Quiet, stage: &Stage) {
        self.asked = false;
        let mac = stage.world.options.arrival == Arrival::NextTurn;
        if did != Quiet::Ran && !self.spoke {
            // Telling it ended its composition.
            self.marked.clear();
        }
        // It asks again if UIKit can still have something.
        if (did == Quiet::Ran && !mac) || call.out.contains(&Effect::AskQuiet) {
            return;
        }
        if !self.spoke && self.marked.is_empty() {
            self.busy = false;
            self.pending = 0;
            self.taken_back = false;
            self.window = vec![stage.cursor()];
            self.since = call.at;
            self.carried &= self.keys_down > 0;
        }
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
                self.busy = true;
                self.pending += 1;
                return;
            }
            Word::Forwarded(_) => {
                self.busy = true;
                self.pending += 1;
                return;
            }
            _ => return,
        };
        let Some(stroke) = &call.spelled.stroke else {
            return;
        };
        if matches!(
            key.class,
            Class::Escape | Class::Delete | Class::Stop | Class::Return
        ) && (self.busy || !self.marked.is_empty())
        {
            self.taken_back = true;
            for token in self.tokens.iter_mut().filter(|token| token.said) {
                token.must = false;
            }
        }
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
        if call.answer == Some(false) {
            // UIKit types it.
            self.busy = true;
            self.pending += 1;
            return;
        }
        let spots: Vec<Spot> = stage.cursor().into_iter().collect();
        let name = stroke.key.chars().next().filter(|_| {
            matches!(
                key.class,
                Class::Letter | Class::Digit | Class::Sign | Class::Accent | Class::Dead
            )
        });
        let typed = stroke.text.as_deref().filter(|_| key.class.types());
        let letter = typed.and_then(|text| text.chars().next()).or(name);
        let what = name.map_or_else(|| What::Key(stroke.key.clone()), What::Letter);
        let cursor = stage.cursor();
        let pressed = self.down.iter().find(|(key, _)| *key == stroke.key);
        let left = pressed.is_some_and(|(_, spot)| *spot != cursor);
        if again && left {
            self.barred = Some((what, Fault::GoesOn));
            return;
        }
        if again {
            // It repeats what its key typed, if it still may.
            for token in &mut self.tokens {
                let same = match &token.what {
                    What::Letter(char) => name == Some(*char),
                    What::Key(key) => *key == stroke.key,
                };
                if same && token.spots == spots {
                    token.again += 1;
                }
            }
            return;
        }
        if matches!(call.word, Word::Down(_)) {
            self.down.retain(|(key, _)| *key != stroke.key);
            self.down.push((stroke.key.clone(), cursor));
        }
        let options = stage.world.options;
        let command = key.mods.has(Mods::COMMAND) && !options.command_is_control;
        let chord = key.mods.has(Mods::CONTROL) || command || key.mods.has(Mods::FUNCTION);
        if field.is_some() {
            self.barred = Some((what, Fault::Misrouted));
        }
        match letter {
            // A chord or a dead key types nothing in a field.
            Some(_) if command || (field.is_some() && (chord || typed.is_none())) => {}
            Some(char) => {
                self.token(What::Letter(char), spots, call.at, true);
                if let Some(token) = self.tokens.last_mut() {
                    token.chord = typed.is_none();
                }
            }
            None if field.is_some() || command => {}
            None => {
                // Before it was quiet UIKit can make a Delete of its own.
                let own = self.asked && key.class == Class::Delete;
                let quiet = !self.busy && self.marked.is_empty();
                let certain = quiet && !own && !core.has_open_word();
                self.token(What::Key(stroke.key.clone()), spots, call.at, certain);
            }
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
        self.spoke = true;
        self.busy = true;
        // The same text again is typed again if a press can have brought it
        // that brought nothing new. One letter can be the same by chance, or
        // because its key is held.
        let new = call.spelled.new.len();
        let typed = self.pending > new || text.chars().count() <= new + 1;
        self.pending = self.pending.saturating_sub(1);
        let window: Vec<Spot> = self.window.iter().flatten().copied().collect();
        for char in text.chars().filter(|char| !call.spelled.new.contains(char)) {
            let state = self.letter(char).map(|token| token.state);
            if state.is_some_and(|state| state != State::Way) && typed {
                self.said(char, window.clone(), call.at, false);
            } else if let Some(token) = self.letter(char).filter(|one| one.state == State::Over) {
                // It is back, or was never gone.
                token.state = State::Way;
                token.must = false;
            }
        }
        let certain = !self.taken_back && !self.carried && !self.window.contains(&None);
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
                note(&mut self.edited, FieldId(*field), true);
                note(&mut self.moved, FieldId(*field), true);
            }
            Word::PasteText(Id(field), _) => {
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
                    let letter = text.chars().next().map(What::Letter);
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
            let text = core.field(field.id).map_or("", |document| document.text());
            let old = self.fields.iter().find(|(id, _)| *id == field.id);
            let old = old.map(|(_, text)| text.clone()).unwrap_or_default();
            self.compare(call, field.id, &old, text);
            fields.push((field.id, text.to_owned()));
        }
        self.fields = fields;
        let open = |id: &FieldId| stage.exists(Spot::Field(id.0));
        self.moved.retain(open);
        self.edited.retain(open);
        let selected = |document: &yebisu_input::Document| !document.selected().is_empty();
        self.selected = core.document().is_some_and(selected);
    }

    /// The text of one field before and after a call.
    fn compare(&mut self, call: &Call, field: FieldId, old: &str, new: &str) {
        let spot = Spot::Field(field.0);
        let mut left: Vec<char> = new.chars().collect();
        for char in old.chars() {
            if let Some(at) = left.iter().position(|one| *one == char) {
                left.remove(at);
                continue;
            }
            let excused = self.selected
                || self.edited.contains(&field)
                || matches!(call.word, Word::Insert(span, _) | Word::Mark(span, ..) if !is_whole(span));
            let mut lost = None;
            let here = |token: &&mut Token| token.state == State::Arrived(spot);
            if let Some(token) = self.letter(char).filter(here) {
                if token.must && !excused {
                    lost = Some(token.clone());
                }
                token.state = State::Over;
            }
            if let Some(token) = lost {
                self.fault(call.at, Fault::Lost, token);
            }
        }
        for char in left {
            self.arrive(call.at, &What::Letter(char), spot);
        }
        if self.moved.contains(&field) {
            return;
        }
        // One letter typed after another stands behind it.
        let mut behind: Option<Token> = None;
        for char in new.chars() {
            let token = self.letter(char).map(|token| token.clone());
            let Some(token) = token.filter(|token| token.state == State::Arrived(spot)) else {
                continue;
            };
            if behind
                .as_ref()
                .is_some_and(|before| token.last < before.first)
            {
                self.fault(call.at, Fault::Overtaken, token);
                return;
            }
            behind = Some(token);
        }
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
            let overtaken = self.tokens.iter().find(before).cloned();
            if let Some(overtaken) = overtaken {
                self.fault(call, Fault::Overtaken, overtaken);
            }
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
        let mut found = None;
        for token in &mut self.tokens {
            if token.state != State::Way {
                continue;
            }
            let has = match &token.what {
                What::Letter(char) if !token.chord => held.contains(*char),
                _ => !idle,
            };
            // Of two places one is gone: it may be the one it was for.
            let sure = token.must && token.spots.iter().all(|spot| stage.exists(*spot));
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
                let shown = matches!(&token.what, What::Letter(char) if open.contains(*char));
                if !nothing_left || !now || shown {
                    continue;
                }
                Fault::Kept
            };
            if sure {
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
