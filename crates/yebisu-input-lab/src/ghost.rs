//! What was typed and where it has to arrive. This is the specification: it
//! looks at what reaches terminals and fields, never at how.
use yebisu_input::{Item, Mods, Phase};

use crate::{
    app::{App, Spot, Surface, Term},
    machine::Did,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Fault {
    /// Typed at a cursor and gone.
    Lost,
    /// Arrived twice, or although nobody typed it.
    Doubled,
    /// Arrived somewhere else.
    Misrouted,
    /// Arrived before something typed earlier.
    Overtaken,
    /// Typed for the input source and arrived as the plain key: a Latin
    /// letter in the middle of a Japanese word.
    Raw,
    /// The program was told of a press and never of its release.
    Stuck,
    /// Something typed can no longer arrive, and the person was not told.
    Silent,
    /// Typing does nothing until the terminal is tapped, or the software
    /// keyboard closed although a cursor is shown.
    Dead,
}

impl Fault {
    pub const ALL: [Self; 8] = [
        Self::Lost,
        Self::Doubled,
        Self::Misrouted,
        Self::Overtaken,
        Self::Raw,
        Self::Stuck,
        Self::Silent,
        Self::Dead,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lost => "lost",
            Self::Doubled => "doubled",
            Self::Misrouted => "misrouted",
            Self::Overtaken => "overtaken",
            Self::Raw => "raw",
            Self::Stuck => "stuck",
            Self::Silent => "silent",
            Self::Dead => "dead",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Char(char),
    Key(&'static str),
    /// Delete in a field: it takes the character before it.
    Erase,
    Paste,
    /// The paste shortcut was pressed: what it pastes comes before anything
    /// typed later, even if the app gets to it later.
    PasteKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// On its way.
    Open,
    /// In the text of its field.
    Landed,
    /// Its place is gone, or the person took it back. It must not arrive.
    Void,
    /// The person ended it and UIKit did not say so: it is still shown, and
    /// goes where it is shown or away with the next letter.
    Loose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub what: What,
    /// The place that showed the cursor. `None`: no cursor was shown.
    pub spot: Option<Spot>,
    pub state: State,
    /// It was typed with Control, or with Control latched on the key band,
    /// and is to arrive the same way.
    pub control: bool,
    /// The input source is to have it and has not had it yet.
    pub composes: bool,
    /// The program wanted releases when it was typed.
    pub release: bool,
    pub undone: Undone,
    /// It was typed for a field that a job holds. The field says no to it, or
    /// takes it once the job is done.
    pub asks: bool,
    /// It is to stand in one character with the letter before it.
    pub joins: bool,
}

impl Token {
    /// The place in the order of a Delete that is to arrive only if the letter
    /// it took does.
    fn is_a_place(&self) -> bool {
        matches!(self.what, What::Key(_)) && self.undone == Undone::With
    }
}

/// Where a Korean word stands. Two letters make a syllable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Word {
    /// Something else happened since: UIKit may go on with it or not.
    Unknown,
    #[default]
    Begins,
    First,
}

/// Whether a Delete took a character back before it arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Undone {
    No,
    /// With the letter behind it, in one character.
    With,
    Last,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ghost {
    pub tokens: Vec<Token>,
    /// Keys whose press a program was told of and whose release it was not.
    pub owed: Vec<Owed>,
    /// What the app has to be told of a key.
    pub due: Vec<Due>,
    /// Something typed has no terminal any more, and nothing was said yet.
    pub unsaid: bool,
    /// A job holds the fields of this surface, which show these texts.
    pub held: Option<(Surface, Vec<String>)>,
    /// A field said in this step that it does not take something.
    pub declined: bool,
    /// A refusal was said in this step.
    pub said: bool,
    /// The program wants releases now.
    pub asks: bool,
    /// Fields in which an arrow moved the caret: what is typed next stands
    /// anywhere.
    pub moved: Vec<Spot>,
    /// How many letters of a Korean syllable are typed here.
    pub word: Word,
    /// A field whose text is selected: what is typed next takes its place.
    pub selected: Vec<Spot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Owed {
    pub term: Term,
    pub key: &'static str,
    /// The program asked for releases when the key went down, and still did
    /// when it got the press. Otherwise the release may come, and may not.
    pub wanted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Due {
    pub did: Did,
    /// Where the key was pressed.
    pub spot: Option<Spot>,
    /// The place was left while the key waited: it may still act, or not.
    pub excused: bool,
}

/// What is known of the text on its way when fields are compared.
#[derive(Clone, Copy, Debug)]
pub struct Way<'a> {
    /// Text the input code or UIKit still holds.
    pub held: &'a str,
    /// UIKit has nothing left to deliver and the app nothing to ask.
    pub quiet: bool,
    /// Something waits for a terminal: its frame, an answer, a paste.
    pub waits: bool,
    /// Control keys whose turn has not come: they act where the cursor is
    /// then.
    pub chords: &'a [&'static str],
    /// The names of the hardware keys that are down.
    pub down: &'a [&'static str],
    /// The input code is held to the new contract (`Machine::strict`).
    pub strict: bool,
    /// An accent waits for the next key.
    pub dead: bool,
}

/// The clipboard's text, for a field. No letter has this name.
pub const PASTED: char = '9';

/// What a field holds when it opens, where it holds anything. No letter has
/// these names.
pub const FILLED: &str = "78";

/// Key names are few and fixed.
pub fn name(key: &str) -> &'static str {
    match key {
        "enter" => "enter",
        "escape" => "escape",
        "backspace" => "backspace",
        "left" => "left",
        "b" => "alt-b",
        "u" => "alt-u",
        "tab" => "tab",
        "f1" => "f1",
        "e" => "e",
        "c" => "c",
        _ => "other",
    }
}

/// A shortcut that waits is to open the surface of `spot`.
fn opens(due: &[Due], spot: Spot) -> bool {
    let Spot::Field(surface, _) = spot else {
        return false;
    };
    let mut due = due.iter();
    due.any(|due| !due.excused && due.did == Did::Open(surface))
}

fn goes_to(spot: Option<Spot>, term: Term) -> bool {
    matches!(spot, Some(Spot::Terminal(to) | Spot::Switch(to)) if to == term)
}

impl Ghost {
    pub fn typed(&mut self, what: What, spot: Option<Spot>) {
        self.typed_with(what, spot, false);
    }

    pub fn typed_with(&mut self, what: What, spot: Option<Spot>, control: bool) {
        let held = self.is_held(spot);
        if held && what == What::Erase {
            // It deletes nothing.
            return;
        }
        let replaces = matches!(what, What::Char(_) | What::Erase);
        if let Some(at) = self.selected.iter().position(|one| Some(*one) == spot)
            && replaces
        {
            self.selected.remove(at);
            for token in &mut self.tokens {
                if token.spot == spot {
                    token.state = State::Void;
                }
            }
        }
        let asks = held && matches!(what, What::Char(_));
        let state = if asks {
            State::Loose
        } else if spot.is_some() {
            State::Open
        } else {
            State::Void
        };
        self.tokens.push(Token {
            what,
            spot,
            state,
            control,
            composes: false,
            undone: Undone::No,
            asks,
            joins: false,
            // A character has no release.
            release: self.asks && (control || matches!(what, What::Key(_))),
        });
    }

    /// The app put `FILLED` into a field that opened.
    pub fn filled(&mut self, spot: Spot, selected: bool) {
        for char in FILLED.chars() {
            self.typed(What::Char(char), Some(spot));
        }
        if selected {
            self.selected.push(spot);
        }
    }

    /// The letter typed last is for the input source.
    pub fn composes(&mut self) {
        if let Some(token) = self.tokens.last_mut() {
            token.composes = true;
        }
    }

    /// A Korean letter is typed. The second of a syllable is to join the first.
    pub fn joins(&mut self) {
        self.word = match self.word {
            Word::Unknown => Word::Unknown,
            Word::Begins => Word::First,
            Word::First => {
                if let Some(token) = self.tokens.last_mut() {
                    token.joins = true;
                }
                Word::Begins
            }
        };
    }

    /// The input source got the letter. `alone`: it begins a syllable.
    pub fn joined(&mut self, char: char, alone: bool, faults: &mut Vec<Fault>) {
        let mut tokens = self.tokens.iter_mut();
        if let Some(token) = tokens.find(|token| token.what == What::Char(char))
            && std::mem::take(&mut token.joins)
            && alone
        {
            faults.push(Fault::Raw);
        }
    }

    /// The input source got the letter.
    pub fn composed(&mut self, char: char) {
        let waits = |token: &&mut Token| token.what == What::Char(char) && token.composes;
        if let Some(token) = self.tokens.iter_mut().find(waits) {
            token.composes = false;
        }
    }

    /// The switch to `term` happened: it is a terminal like any other now.
    pub fn answered(&mut self, term: Term) {
        for token in &mut self.tokens {
            if token.spot == Some(Spot::Switch(term)) {
                token.spot = Some(Spot::Terminal(term));
            }
        }
        for due in &mut self.due {
            if due.spot == Some(Spot::Switch(term)) {
                due.spot = Some(Spot::Terminal(term));
            }
        }
    }

    /// The person was told that something did not arrive.
    pub fn refused(&mut self, why: &str) {
        self.declined |= why.ends_with("_field");
        // A field that does not take a character is another matter.
        if ["_terminal_gone", "_switch_failed", "_no_cursor"]
            .iter()
            .any(|end| why.ends_with(end))
        {
            self.unsaid = false;
            self.said = true;
        }
    }

    /// The app was told what a key came to.
    pub fn did(&mut self, did: Did, faults: &mut Vec<Fault>) {
        // What has to happen comes before what only may.
        let of = |excused| {
            let mut due = self.due.iter();
            due.position(|due| due.did == did && due.excused == excused)
        };
        match of(false).or_else(|| of(true)) {
            Some(at) => {
                self.due.remove(at);
            }
            // Nobody pressed a key for it, or once only.
            None => faults.push(Fault::Doubled),
        }
        if let Did::Focus(surface, field) = did {
            let spot = Spot::Field(surface, field);
            let shown = |token: &Token| token.spot == Some(spot) && token.state == State::Landed;
            if self.tokens.iter().any(shown) && !self.selected.contains(&spot) {
                self.selected.push(spot);
            }
        }
    }

    /// A surface closed. What was typed there goes with it, also when the same
    /// step opens it again.
    pub fn closed(&mut self, surface: Surface) {
        let of = |spot: &Spot| matches!(spot, Spot::Field(of, _) if *of == surface);
        for token in &mut self.tokens {
            if token.spot.as_ref().is_some_and(of) {
                token.state = State::Void;
            }
        }
        self.moved.retain(|spot| !of(spot));
        self.selected.retain(|spot| !of(spot));
        self.due.retain(|due| !due.spot.as_ref().is_some_and(of));
    }

    /// A job begins with the text of `surface`, which is `texts`. That does
    /// not change until it is done.
    pub fn hold(&mut self, surface: Surface, texts: Vec<String>) {
        self.held = Some((surface, texts));
        // A Delete on its way was for a letter that the field refuses, or
        // comes too late for the text the job reads.
        self.tokens.retain(|token| {
            let there = matches!(token.spot, Some(Spot::Field(of, _)) if of == surface);
            !(there && token.what == What::Erase)
        });
        for token in &mut self.tokens {
            let there = matches!(token.spot, Some(Spot::Field(of, _)) if of == surface);
            if there && token.state == State::Open && matches!(token.what, What::Char(_)) {
                token.state = State::Loose;
                token.asks = true;
            }
        }
        self.word = Word::Unknown;
    }

    pub fn is_held(&self, spot: Option<Spot>) -> bool {
        let of = |(held, _): &(Surface, Vec<String>)| matches!(spot, Some(Spot::Field(surface, _)) if surface == *held);
        self.held.as_ref().is_some_and(of)
    }

    /// The letter must not arrive any more.
    pub fn is_void(&self, char: char) -> bool {
        let it = |token: &&Token| token.what == What::Char(char);
        let token = self.tokens.iter().find(it);
        token.is_some_and(|token| token.state == State::Void)
    }

    /// What `text` names is not judged, and can still arrive.
    pub fn may_come(&self, text: &str) -> bool {
        let named = |what| matches!(what, What::Char(char) if text.contains(char));
        let mut tokens = self.tokens.iter();
        tokens.any(|token| token.state == State::Loose && !token.asks && named(token.what))
    }

    /// The person takes back what `text` names.
    pub fn void(&mut self, text: &str) {
        for char in text.chars() {
            if let Some(token) = self
                .tokens
                .iter_mut()
                .rev()
                .find(|token| token.what == What::Char(char) && token.state != State::Void)
            {
                token.state = State::Void;
            }
        }
    }

    /// The turn of a Control chord that waited has come: it acts in the place it
    /// was pressed in, in the order it was pressed. `None`: the input source uses it.
    pub fn its_turn(&mut self, key: &'static str, spot: Option<Spot>) {
        let what = What::Key(key);
        let Some(at) = self.tokens.iter().position(|token| token.what == what) else {
            // Its place is gone, or it was a field's.
            return;
        };
        if spot.is_none() {
            self.tokens.remove(at);
        } else if self.tokens[at].spot != spot && key == "c" {
            // It took back the composition that left with its place.
            let place = self.tokens[at].spot;
            for token in &mut self.tokens[..at] {
                let letter = matches!(token.what, What::Char(_)) && token.state == State::Open;
                if letter && token.spot == place {
                    token.state = State::Loose;
                }
            }
        } else if self.tokens[at].spot == spot {
            let token = &mut self.tokens[at];
            token.state = State::Open;
            token.control = true;
            token.release = self.asks;
        }
    }

    /// A key repeats although its place was left, and another one is down: it
    /// may go to the cursor, and it may not.
    pub fn excuse(&mut self, char: char, spot: Option<Spot>) {
        for token in &mut self.tokens {
            let nowhere = token.state == State::Void && token.spot.is_none();
            if token.what == What::Char(char) && nowhere && spot.is_some() {
                token.spot = spot;
                token.state = State::Loose;
            }
        }
    }

    pub fn accent_at(&self, spot: Option<Spot>) -> bool {
        self.tokens.iter().any(|token| {
            token.what == What::Char('^') && token.spot == spot && token.state == State::Open
        })
    }

    /// The key may arrive where it was pressed, and may not.
    pub fn loosen_keys(&mut self, key: &'static str) {
        for token in &mut self.tokens {
            if token.what == What::Key(key) && token.state == State::Open {
                token.state = State::Loose;
            }
        }
    }

    /// What was recorded last may happen, and may not.
    /// A letter that was typed at `spot` is still on its way there.
    pub fn waits_at(&self, spot: Option<Spot>) -> bool {
        let char = |what| matches!(what, What::Char(_));
        let mut tokens = self.tokens.iter();
        tokens.any(|token| token.spot == spot && token.state == State::Open && char(token.what))
    }

    pub fn loosen_last(&mut self) {
        if let Some(token) = self.tokens.last_mut() {
            token.state = State::Loose;
        }
    }

    /// Control-C is still on its way: what it takes back may arrive before it.
    pub fn interrupted_too_late(&mut self) {
        let interrupt = |token: &Token| token.what == What::Key("c") && token.state == State::Open;
        let Some(at) = self.tokens.iter().position(interrupt) else {
            return;
        };
        let spot = self.tokens[at].spot;
        for token in &mut self.tokens[..at] {
            if token.spot == spot && matches!(token.what, What::Char(_)) {
                token.state = State::Loose;
            }
        }
    }

    /// The character a Delete at `spot` takes: the last thing typed there,
    /// unless it was taken already. `None`: that was a key, or has arrived.
    pub fn last_typed(&self, spot: Option<Spot>) -> Option<(char, State)> {
        let there = |token: &&Token| {
            token.spot == spot && token.state != State::Void && token.undone == Undone::No
        };
        let last = self.tokens.iter().rev().find(there)?;
        match last.what {
            What::Char(char) => Some((char, last.state)),
            _ => None,
        }
    }

    /// The character that was typed last at `spot`, however many Deletes are
    /// behind it.
    pub fn last_char(&self, spot: Option<Spot>) -> Option<(char, State)> {
        let mut tokens = self.tokens.iter().rev();
        tokens.find_map(|token| match token.what {
            What::Char(char) if token.spot == spot && token.state != State::Void => {
                Some((char, token.state))
            }
            _ => None,
        })
    }

    /// A Delete takes back what is on its way to a terminal: the letters
    /// `text` of one character. Either it never arrives, or the program gets
    /// the Delete after it.
    pub fn undo(&mut self, text: &str, spot: Option<Spot>) {
        let last = text.chars().next_back();
        for char in text.chars() {
            let it = |token: &&mut Token| {
                token.what == What::Char(char) && token.spot == spot && token.state != State::Void
            };
            if let Some(token) = self.tokens.iter_mut().rev().find(it) {
                token.state = State::Loose;
                token.undone = if last == Some(char) {
                    Undone::Last
                } else {
                    Undone::With
                };
            }
        }
        self.typed(What::Key("backspace"), spot);
        if let Some(delete) = self.tokens.last_mut() {
            delete.state = State::Void;
            delete.undone = Undone::With;
        }
    }

    /// A letter went out that a Delete took back: so has the Delete to, in the
    /// place it has in the order.
    fn sends_its_delete(&mut self, spot: Option<Spot>) {
        let waits = |token: &&mut Token| token.is_a_place() && token.spot == spot;
        if let Some(delete) = self.tokens.iter_mut().find(waits) {
            delete.state = State::Open;
            delete.undone = Undone::No;
        }
    }

    /// Where the letter `char` was typed that is not lost sight of yet.
    pub fn spot_of(&self, char: char) -> Option<Spot> {
        let mut tokens = self.tokens.iter().rev();
        tokens.find(|token| token.what == What::Char(char))?.spot
    }

    /// Nothing typed at `spot` as `char` is on its way.
    pub fn has_arrived(&self, char: char, spot: Option<Spot>) -> bool {
        let there = |token: &Token| token.what == What::Char(char) && token.spot == spot;
        !self.tokens.iter().any(there)
    }

    /// The input source took `text` out of its composition. In a field the
    /// recorded Delete stands for that.
    pub fn taken_back(&mut self, text: &str) {
        for char in text.chars() {
            let it = |token: &&mut Token| {
                let field = matches!(token.spot, Some(Spot::Field(..)));
                token.what == What::Char(char) && token.state != State::Void && !field
            };
            if let Some(token) = self.tokens.iter_mut().rev().find(it) {
                token.state = State::Void;
            }
        }
    }

    /// The person ends `text` and it is still shown.
    pub fn loosen(&mut self, text: &str) {
        for token in &mut self.tokens {
            if matches!(token.what, What::Char(char) if text.contains(char))
                && token.state != State::Void
            {
                token.state = State::Loose;
            }
        }
    }

    /// The Deletes on their way to `spot` are for letters that an Escape behind
    /// them takes back, or a Return: nobody can say what each of them took.
    pub fn loosen_deletes(&mut self, spot: Option<Spot>) {
        for token in &mut self.tokens {
            if token.what == What::Erase && token.spot == spot && token.state == State::Open {
                token.state = State::Loose;
            }
        }
    }

    /// The paste shortcut went down at a terminal.
    pub fn paste_key(&mut self, spot: Option<Spot>) {
        if matches!(spot, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            self.tokens.push(Token {
                what: What::PasteKey,
                spot,
                state: State::Void,
                control: false,
                composes: false,
                undone: Undone::No,
                asks: false,
                joins: false,
                release: false,
            });
        }
    }

    /// The app starts a paste.
    pub fn paste(&mut self, spot: Option<Spot>) {
        self.typed(What::Paste, spot);
        let pressed = |token: &Token| token.what == What::PasteKey;
        if let Some(at) = self.tokens.iter().position(pressed) {
            self.tokens.swap_remove(at);
        }
    }

    /// A character free to stand for the next letter.
    pub fn letter(&self, held: &str) -> Option<char> {
        ('1'..='4').find(|char| {
            !held.contains(*char)
                && !self
                    .tokens
                    .iter()
                    .any(|token| token.what == What::Char(*char))
        })
    }

    /// Whether the program wanted releases when `what` was typed.
    fn arrive(&mut self, term: Term, what: What, control: bool, faults: &mut Vec<Fault>) -> bool {
        let same = |token: &Token| token.what == what && token.control == control;
        let here = |token: &Token| {
            same(token)
                && matches!(token.state, State::Open | State::Loose)
                && goes_to(token.spot, term)
        };
        if let Some(at) = self.tokens.iter().position(here) {
            let overtaken = self.tokens[..at]
                .iter()
                .any(|token| token.state == State::Open && goes_to(token.spot, term));
            if overtaken {
                faults.push(Fault::Overtaken);
            }
            let token = self.tokens.remove(at);
            if token.composes {
                faults.push(Fault::Raw);
            }
            if token.undone == Undone::Last {
                self.sends_its_delete(token.spot);
            }
            return token.release;
        }
        if let Some(at) = self
            .tokens
            .iter()
            .position(|token| same(token) && token.state != State::Landed)
        {
            // It was meant for another place, or for none.
            faults.push(Fault::Misrouted);
            self.tokens.remove(at);
        } else {
            faults.push(Fault::Doubled);
        }
        false
    }

    /// A terminal got `item`.
    pub fn sent(&mut self, app: &App, term: Term, item: &Item, faults: &mut Vec<Fault>) {
        let (stroke, phase) = match item {
            Item::Text(text) => {
                for char in text.chars() {
                    self.arrive(term, What::Char(char), false, faults);
                }
                return;
            }
            Item::Paste(_) => {
                self.arrive(term, What::Paste, false, faults);
                return;
            }
            Item::Key(stroke, phase) => (stroke, phase),
        };
        let key = name(&stroke.key);
        if *phase == Phase::Release {
            self.released(term, key, faults);
            return;
        }
        // A letter with a latched modifier is a key here. The accent of a
        // dead key has no text.
        let accent = stroke.key.chars().next().filter(|key| *key == '^');
        let typed = stroke.text.as_deref().and_then(|text| text.chars().next());
        let typed = typed.or(accent).filter(|_| !stroke.mods.has(Mods::ALT));
        let what = typed.map_or(What::Key(key), What::Char);
        let release = self.arrive(term, what, stroke.mods.has(Mods::CONTROL), faults);
        let mine = |owed: &Owed| owed.term == term && owed.key == key;
        if *phase == Phase::Press && app.reported && !self.owed.iter().any(mine) {
            self.owed.push(Owed {
                term,
                key,
                wanted: release && app.report_all,
            });
        }
    }

    fn released(&mut self, term: Term, key: &'static str, faults: &mut Vec<Fault>) {
        let pressed = |owed: &Owed| owed.key == key;
        let mine = |owed: &Owed| owed.term == term && pressed(owed);
        if let Some(at) = self.owed.iter().position(mine) {
            self.owed.remove(at);
        } else if self.owed.iter().any(pressed) {
            faults.push(Fault::Misrouted);
        } else {
            faults.push(Fault::Doubled);
        }
    }

    /// Every key is up and nothing is on its way: a program still waits for
    /// a release.
    pub fn stuck(&self) -> bool {
        self.owed.iter().any(|owed| owed.wanted)
    }

    /// Compares the text of every open field with what was typed there, and
    /// forgets what can no longer arrive.
    pub fn check(
        &mut self,
        app: &App,
        fields: &[((Surface, u8), String)],
        way: Way,
        faults: &mut Vec<Fault>,
    ) {
        for token in &mut self.tokens {
            let waits = way.dead && token.what == What::Char('^') && token.state == State::Open;
            if waits && !self.said {
                // With its place gone the next key brings it to light.
                continue;
            }
            if matches!(token.what, What::Key(key) if way.chords.contains(&key)) {
                continue;
            }
            if token.spot.is_some_and(|spot| opens(&self.due, spot)) {
                continue;
            }
            if token.spot.is_none_or(|spot| !app.exists(spot)) {
                // What was typed in a field goes with it, as the person sees.
                let sent = !matches!(token.spot, Some(Spot::Field(..)) | None)
                    && !matches!(token.what, What::PasteKey);
                self.unsaid |= way.strict && sent && token.state == State::Open && !self.said;
                token.state = State::Void;
            }
        }
        let said = std::mem::take(&mut self.said);
        let declined = std::mem::take(&mut self.declined);
        if let Some((surface, texts)) = &self.held {
            let shown = fields.iter().filter(|((of, _), _)| of == surface);
            if !shown.map(|(_, text)| text).eq(texts) {
                // The job read another text than the field has.
                faults.push(Fault::Misrouted);
            }
        }
        for ((surface, field), text) in fields {
            self.check_field(Spot::Field(*surface, *field), text, way, faults);
        }
        for token in &mut self.tokens {
            if token.state == State::Landed && std::mem::take(&mut token.composes) {
                faults.push(Fault::Raw);
            }
        }
        let taken: Vec<_> = self
            .tokens
            .iter()
            .filter(|token| token.undone == Undone::Last && token.state != State::Void)
            .map(|token| token.spot)
            .collect();
        // A letter that may be gone stays in the record while a Delete behind it
        // is not settled: it can be what that took (`check_field`).
        let erases = |token: &Token| token.what == What::Erase && token.state != State::Void;
        let mut behind: Vec<_> = self
            .tokens
            .iter()
            .filter(|one| erases(one))
            .map(|one| one.spot)
            .collect();
        let mut kept = Vec::new();
        for mut token in std::mem::take(&mut self.tokens) {
            if erases(&token) {
                behind.remove(0);
            }
            let keep = match (token.what, token.state) {
                _ if token.is_a_place() => taken.contains(&token.spot),
                // Keys and pastes are either sent or in the input code; the
                // settled probe finds one that never comes.
                (What::PasteKey, _) => true,
                (What::Key(_) | What::Paste | What::Erase, state) => state != State::Void,
                // `check_field` decided on these.
                (What::Char(_), State::Landed) => true,
                (What::Char(char), State::Void | State::Loose) => {
                    let landed = shows(fields, token.spot, char);
                    if token.asks && landed && token.state == State::Loose {
                        // The job is done, and the letter is one like any other.
                        token.asks = false;
                        token.state = State::Landed;
                    }
                    let there = way.held.contains(char) || landed;
                    if token.asks && !there && !declined && token.state == State::Loose {
                        faults.push(Fault::Silent);
                    }
                    there || (!token.asks && behind.contains(&token.spot))
                }
                (What::Char(char), State::Open) => {
                    let held = way.held.contains(char) || (char == PASTED && !way.quiet);
                    // The surface it was typed for does not open any more.
                    let ahead = token.spot.is_some_and(|spot| !app.exists(spot));
                    if !held && !(ahead && said) {
                        faults.push(Fault::Lost);
                    }
                    held
                }
            };
            if keep {
                kept.push(token);
            }
        }
        self.tokens = kept;
        self.owed.retain(|owed| {
            let comes = !way.quiet || way.waits || way.down.contains(&owed.key);
            app.alive(owed.term) && (owed.wanted || comes)
        });
        self.owed.sort_by_key(|owed| (owed.term, owed.key));
        for at in 0..self.due.len() {
            let spot = self.due[at].spot;
            let comes = spot.is_some_and(|spot| opens(&self.due[..at], spot));
            self.due[at].excused |= !comes && spot != app.cursor();
        }
        self.due.retain(|due| !(due.excused && way.quiet));
    }

    /// One field: every character there was typed there, in this order, and
    /// one that is missing was deleted or is on its way.
    fn check_field(&mut self, spot: Spot, text: &str, way: Way, faults: &mut Vec<Fault>) {
        let mut left: Vec<char> = text.chars().collect();
        let mut take = |char: char| {
            let at = left.iter().position(|left| *left == char);
            at.map(|at| left.remove(at)).is_some()
        };
        let here = |token: &Token| token.spot == Some(spot);
        let mut missing = Vec::new();
        for (at, token) in self
            .tokens
            .iter_mut()
            .enumerate()
            .filter(|(_, one)| here(one))
        {
            let What::Char(char) = token.what else {
                continue;
            };
            if matches!(token.state, State::Void | State::Loose) {
                continue;
            }
            if take(char) {
                token.state = State::Landed;
            } else {
                token.state = State::Open;
                // A paste that waits its turn is held as a key.
                let waits = char == PASTED && !way.quiet;
                if !way.held.contains(char) && !waits {
                    missing.push(at);
                }
            }
        }
        // What was taken back can still be shown until UIKit has heard of it.
        let mut hidden = Vec::new();
        for (at, token) in self.tokens.iter().enumerate().filter(|(_, one)| here(one)) {
            if let What::Char(char) = token.what
                && matches!(token.state, State::Void | State::Loose)
                && !take(char)
            {
                hidden.push(at);
            }
        }
        for char in left {
            let elsewhere = |token: &Token| token.what == What::Char(char) && !here(token);
            faults.push(if self.tokens.iter().any(elsewhere) {
                Fault::Misrouted
            } else {
                Fault::Doubled
            });
        }
        let moved = self.moved.contains(&spot);
        let mut gone = Vec::new();
        for at in missing.iter().rev().copied() {
            // The Delete that took it: typed after it, with nothing between
            // them that is still there or on its way.
            let stays = |index: usize| {
                let token = &self.tokens[index];
                let typed = matches!(token.what, What::Char(_));
                let there = matches!(token.state, State::Landed | State::Open);
                typed && there && here(token) && !missing.contains(&index)
            };
            let delete = (at + 1..self.tokens.len()).find(|index| {
                self.tokens[*index].what == What::Erase
                    && here(&self.tokens[*index])
                    && !gone.contains(index)
                    && (moved || !(at + 1..*index).any(stays))
            });
            match delete {
                Some(delete) => gone.extend([at, delete]),
                None => {
                    faults.push(Fault::Lost);
                    gone.push(at);
                }
            }
        }
        if way.quiet {
            for (at, token) in self.tokens.iter().enumerate() {
                if token.what != What::Erase || !here(token) || gone.contains(&at) {
                    continue;
                }
                gone.push(at);
                // It took a letter that was taken back already, or it had
                // nothing to take, or it did nothing.
                if let Some(taken) = hidden.iter().rposition(|hidden| *hidden < at) {
                    hidden.remove(taken);
                    continue;
                }
                let before = |token: &Token| here(token) && token.state == State::Landed;
                let judged = way.strict && !moved && token.state != State::Loose;
                if judged && self.tokens[..at].iter().any(before) {
                    faults.push(Fault::Lost);
                }
            }
        }
        let mut at = 0;
        self.tokens.retain(|_| {
            at += 1;
            !gone.contains(&(at - 1))
        });
        if !moved {
            let mut shown = text.chars();
            let typed = |token: &&Token| here(token) && token.state == State::Landed;
            let in_order = self.tokens.iter().filter(typed).all(
                |token| matches!(token.what, What::Char(char) if shown.any(|shown| shown == char)),
            );
            if !in_order {
                faults.push(Fault::Overtaken);
            }
        }
    }
}

fn shows(fields: &[((Surface, u8), String)], spot: Option<Spot>, char: char) -> bool {
    fields.iter().any(|((surface, field), text)| {
        spot == Some(Spot::Field(*surface, *field)) && text.contains(char)
    })
}
