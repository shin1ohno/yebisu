//! What was typed and where it has to arrive. This is the specification: it
//! looks at what reaches terminals and fields, never at how.
use yebisu_input::{Item, Mods, Phase};

use crate::app::{App, Spot, Surface, Term};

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
    /// The program was told of a press and never of its release.
    Stuck,
    /// Typing does nothing until the terminal is tapped, or the software
    /// keyboard closed although a cursor is shown.
    Dead,
}

impl Fault {
    pub const ALL: [Self; 6] = [
        Self::Lost,
        Self::Doubled,
        Self::Misrouted,
        Self::Overtaken,
        Self::Stuck,
        Self::Dead,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lost => "lost",
            Self::Doubled => "doubled",
            Self::Misrouted => "misrouted",
            Self::Overtaken => "overtaken",
            Self::Stuck => "stuck",
            Self::Dead => "dead",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Char(char),
    Key(&'static str),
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ghost {
    pub tokens: Vec<Token>,
    /// Keys whose press a program was told of and whose release it is owed.
    pub owed: Vec<(Term, &'static str)>,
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
        });
    }

    /// The switch to `term` happened: it is a terminal like any other now.
    pub fn answered(&mut self, term: Term) {
        for token in &mut self.tokens {
            if token.spot == Some(Spot::Switch(term)) {
                token.spot = Some(Spot::Terminal(term));
            }
        }
    }

    /// A surface closed. What was typed there goes with it, also when the same
    /// step opens it again.
    pub fn closed(&mut self, surface: Surface) {
        for token in &mut self.tokens {
            if matches!(token.spot, Some(Spot::Field(of, _)) if of == surface) {
                token.state = State::Void;
            }
        }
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
            self.tokens.remove(at);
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

    /// Compares the text of every open field, `held` by the input code and
    /// by UIKit, with what was typed. `deleted`: the step may take a
    /// character out of a field.
    pub fn check(
        &mut self,
        app: &App,
        fields: &[((Surface, u8), String)],
        held: &str,
        deleted: bool,
        faults: &mut Vec<Fault>,
    ) {
        for ((surface, field), text) in fields {
            let spot = Some(Spot::Field(*surface, *field));
            for (index, char) in text.char_indices() {
                let before = text[..index].matches(char).count();
                let known = self
                    .tokens
                    .iter()
                    .filter(|token| token.what == What::Char(char) && token.spot == spot)
                    .count();
                if before >= known {
                    let elsewhere = self
                        .tokens
                        .iter()
                        .any(|token| token.what == What::Char(char) && token.spot != spot);
                    faults.push(if elsewhere {
                        Fault::Misrouted
                    } else {
                        Fault::Doubled
                    });
                }
            }
        }
        let mut kept = Vec::new();
        for mut token in std::mem::take(&mut self.tokens) {
            let gone = token.spot.is_none_or(|spot| !app.exists(spot));
            if gone {
                token.state = State::Void;
            }
            let What::Char(char) = token.what else {
                // Keys and pastes are either sent or in the input code; the
                // settled probe finds one that never comes.
                if token.state != State::Void || token.what == What::PasteKey {
                    kept.push(token);
                }
                continue;
            };
            let landed = fields.iter().any(|((surface, field), text)| {
                token.spot == Some(Spot::Field(*surface, *field)) && text.contains(char)
            });
            if landed && !matches!(token.state, State::Void | State::Loose) {
                token.state = State::Landed;
                kept.push(token);
                continue;
            }
            let held = held.contains(char);
            match token.state {
                State::Void if held || landed => kept.push(token),
                State::Loose if held || landed => kept.push(token),
                State::Void | State::Loose => {}
                // A deletion that waited can take a letter that waited too.
                State::Open if deleted && !held && matches!(token.spot, Some(Spot::Field(..))) => {}
                State::Landed if deleted || held => {
                    if held {
                        kept.push(token);
                    }
                }
                State::Open if held => kept.push(token),
                State::Open | State::Landed => faults.push(Fault::Lost),
            }
        }
        self.tokens = kept;
        self.owed.retain(|(term, _)| app.alive(*term));
    }
}
