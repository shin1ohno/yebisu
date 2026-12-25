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
    /// Typing does nothing until the terminal is tapped, or the software
    /// keyboard closed although a cursor is shown.
    Dead,
}

impl Fault {
    pub const ALL: [Self; 7] = [
        Self::Lost,
        Self::Doubled,
        Self::Misrouted,
        Self::Overtaken,
        Self::Raw,
        Self::Stuck,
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ghost {
    pub tokens: Vec<Token>,
    /// Keys whose press a program was told of and whose release it is owed.
    pub owed: Vec<(Term, &'static str)>,
    /// What the app has to be told of a key.
    pub due: Vec<Due>,
    /// Fields in which an arrow moved the caret: what is typed next stands
    /// anywhere.
    pub moved: Vec<Spot>,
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
    /// The input code is held to the new contract (`Machine::strict`).
    pub strict: bool,
}

/// Key names are few and fixed.
pub fn name(key: &str) -> &'static str {
    match key {
        "enter" => "enter",
        "escape" => "escape",
        "backspace" => "backspace",
        "left" => "left",
        "e" => "e",
        "c" => "c",
        _ => "other",
    }
}

fn goes_to(spot: Option<Spot>, term: Term) -> bool {
    matches!(spot, Some(Spot::Terminal(to) | Spot::Switch(to)) if to == term)
}

impl Ghost {
    pub fn typed(&mut self, what: What, spot: Option<Spot>) {
        self.typed_with(what, spot, false);
    }

    pub fn typed_with(&mut self, what: What, spot: Option<Spot>, control: bool) {
        let state = if spot.is_some() {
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
        });
    }

    /// The letter typed last is for the input source.
    pub fn composes(&mut self) {
        if let Some(token) = self.tokens.last_mut() {
            token.composes = true;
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

    /// The app was told what a key came to.
    pub fn did(&mut self, did: Did, faults: &mut Vec<Fault>) {
        match self.due.iter().position(|due| due.did == did) {
            Some(at) => {
                self.due.remove(at);
            }
            // Nobody pressed a key for it, or once only.
            None => faults.push(Fault::Doubled),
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
        self.due.retain(|due| !due.spot.as_ref().is_some_and(of));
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

    /// The turn of a Control chord that waited has come: it acts where the cursor is
    /// now, in the order it was pressed. `None`: the input source uses it.
    pub fn its_turn(&mut self, key: &'static str, spot: Option<Spot>) {
        let what = What::Key(key);
        let at = self.tokens.iter().position(|token| token.what == what);
        if let Some(at) = at {
            self.tokens.remove(at);
        }
        if matches!(spot, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            let state = State::Open;
            self.tokens.insert(
                at.unwrap_or(0),
                Token {
                    what,
                    spot,
                    state,
                    control: true,
                    composes: false,
                },
            );
        }
    }

    /// A key repeats although its place was left, and another one is down: it
    /// may go to the cursor, and it may not.
    pub fn excuse(&mut self, char: char, spot: Option<Spot>) {
        for token in &mut self.tokens {
            if token.what == What::Char(char) && token.state == State::Void && spot.is_some() {
                token.spot = spot;
                token.state = State::Loose;
            }
        }
    }

    /// What was recorded last may happen, and may not.
    pub fn loosen_last(&mut self) {
        if let Some(token) = self.tokens.last_mut() {
            token.state = State::Loose;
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

    /// The paste shortcut went down at a terminal.
    pub fn paste_key(&mut self, spot: Option<Spot>) {
        if matches!(spot, Some(Spot::Terminal(_) | Spot::Switch(_))) {
            self.tokens.push(Token {
                what: What::PasteKey,
                spot,
                state: State::Void,
                control: false,
                composes: false,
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

    fn arrive(&mut self, term: Term, what: What, control: bool, faults: &mut Vec<Fault>) {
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
            if self.tokens.remove(at).composes {
                faults.push(Fault::Raw);
            }
        } else if let Some(at) = self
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
    }

    /// A terminal got `item`.
    pub fn sent(&mut self, term: Term, item: &Item, faults: &mut Vec<Fault>) {
        match item {
            Item::Text(text) => {
                for char in text.chars() {
                    self.arrive(term, What::Char(char), false, faults);
                }
            }
            Item::Paste(_) => self.arrive(term, What::Paste, false, faults),
            Item::Key(stroke, phase) => {
                let key = name(&stroke.key);
                match phase {
                    Phase::Press | Phase::Repeat => {
                        let control = stroke.mods.has(Mods::CONTROL);
                        // A letter with a latched modifier is a key here.
                        // The accent of a dead key has no text.
                        let accent = stroke.key.chars().next().filter(|key| *key == '^');
                        let typed = stroke.text.as_deref();
                        match typed.and_then(|text| text.chars().next()).or(accent) {
                            Some(char) => {
                                self.arrive(term, What::Char(char), control, faults);
                            }
                            None => self.arrive(term, What::Key(key), control, faults),
                        }
                    }
                    Phase::Release => {}
                }
            }
        }
    }

    pub fn owes(&mut self, term: Term, item: &Item, report_all: bool) {
        if let Item::Key(stroke, phase) = item {
            let key = name(&stroke.key);
            match phase {
                Phase::Press if report_all && !self.owed.contains(&(term, key)) => {
                    self.owed.push((term, key));
                }
                Phase::Release => self.owed.retain(|owed| *owed != (term, key)),
                Phase::Press | Phase::Repeat => {}
            }
        }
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
            if token.spot.is_none_or(|spot| !app.exists(spot)) {
                token.state = State::Void;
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
        let mut kept = Vec::new();
        for token in std::mem::take(&mut self.tokens) {
            let keep = match (token.what, token.state) {
                // Keys and pastes are either sent or in the input code; the
                // settled probe finds one that never comes.
                (What::PasteKey, _) => true,
                (What::Key(_) | What::Paste | What::Erase, state) => state != State::Void,
                // `check_field` decided on these.
                (What::Char(_), State::Landed) => true,
                (What::Char(char), State::Void | State::Loose) => {
                    way.held.contains(char) || shows(fields, token.spot, char)
                }
                (What::Char(char), State::Open) => {
                    let held = way.held.contains(char);
                    if !held {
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
        self.owed.retain(|(term, _)| app.alive(*term));
        for due in &mut self.due {
            due.excused |= due.spot != app.cursor();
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
                if !way.held.contains(char) {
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
                if way.strict && !moved && self.tokens[..at].iter().any(before) {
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
