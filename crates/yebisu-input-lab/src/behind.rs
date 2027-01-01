//! Keys an input source would have to itself, pressed behind letters it has
//! not worked on yet. The next key says what they do: Return, Escape and
//! Delete are for the composition, and then the ones before them were as well.
//! With any other key they end it and act.
use crate::{
    app::Spot,
    ghost::What,
    machine::{Did, Machine},
    sim::Sim,
    step::Key,
};

/// The names of such keys for a program.
const NAMES: [&str; 4] = ["left", "tab", "f1", "e"];

/// Control-C stops a program, and means nothing in a field.
pub(crate) fn is_sources(key: Key, cursor: Option<Spot>) -> bool {
    matches!(key, Key::Arrow | Key::Tab | Key::Function | Key::Control)
        || (key == Key::Interrupt && matches!(cursor, Some(Spot::Field(..))))
}

impl<M: Machine> Sim<M> {
    /// `key` goes down. The letters it is for, if it is for the composition
    /// that the keys before it wait for.
    pub(crate) fn settle_behind(&mut self, key: Key) -> Option<String> {
        let letters = std::mem::take(&mut self.uikit.behind);
        if letters.is_empty() {
            return None;
        }
        if is_sources(key, self.place_to_be()) && !self.latched {
            self.uikit.behind = letters;
            return None;
        }
        let edits = matches!(key, Key::Return | Key::Escape | Key::Delete);
        if !edits || self.latched {
            for char in letters.chars() {
                if !self.uikit.ended.contains(char) {
                    self.uikit.ended.push(char);
                }
            }
            return None;
        }
        let letter = |what| matches!(what, What::Char(char) if letters.contains(char));
        let mut tokens = self.ghost.tokens.iter();
        let last = tokens.rposition(|token| letter(token.what));
        let mut at = 0;
        self.ghost.tokens.retain(|token| {
            let behind = last.is_some_and(|last| at > last);
            at += 1;
            !(behind && matches!(token.what, What::Key(name) if NAMES.contains(&name)))
        });
        self.ghost
            .due
            .retain(|due| !matches!(due.did, Did::Focus(..)));
        Some(letters)
    }
}
