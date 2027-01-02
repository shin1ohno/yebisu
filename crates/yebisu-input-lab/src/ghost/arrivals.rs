//! What a program gets, against what was typed for it.
use yebisu_input::{Item, Mods, Phase};

use super::{Fault, Ghost, Owed, State, Token, Undone, What, goes_to, name};
use crate::app::{App, Term};

impl Ghost {
    /// Whether the program wanted releases when `what` was typed.
    fn arrive(&mut self, term: Term, what: What, control: bool, faults: &mut Vec<Fault>) -> bool {
        let same = |token: &Token| token.what == what && token.control == control;
        let here = |token: &Token| {
            same(token)
                && matches!(token.state, State::Open | State::Loose)
                && goes_to(token.spot, term)
        };
        let before = |token: &Token| {
            let waits = token.state == State::Open && !token.anywhere;
            waits && goes_to(token.spot, term)
        };
        let waits = |at: usize| self.tokens[..at].iter().any(before);
        // One that is due is meant, and not one of the same name that need not
        // come, unless something else was typed before it.
        let due = |token: &Token| here(token) && token.state == State::Open;
        let due = self.tokens.iter().position(due).filter(|at| !waits(*at));
        if let Some(at) = due.or_else(|| self.tokens.iter().position(here)) {
            let overtaken = waits(at);
            if overtaken && !self.tokens[at].anywhere {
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
        // A letter with a latched modifier is a letter here. The accent of a
        // dead key has no text, and with a modifier it is a key.
        let plain = !stroke.mods.has(Mods::CONTROL);
        let accent = stroke.key.chars().next();
        let accent = accent.filter(|key| *key == '^' && plain);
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
}
