//! What stands in the fields, against what was typed into them.
use super::{Fault, Ghost, PASTED, State, Token, Way, What};
use crate::app::{Spot, Surface};

/// How often `char` stands in the field at `spot`.
pub(super) fn count(fields: &[((Surface, u8), String)], spot: Option<Spot>, char: char) -> usize {
    let there = |surface, field| spot == Some(Spot::Field(surface, field));
    let texts = fields.iter().filter(|((of, field), _)| there(*of, *field));
    let in_one = |text: &str| text.chars().filter(|one| *one == char).count();
    texts.map(|(_, text)| in_one(text)).sum()
}

pub(super) fn shows(fields: &[((Surface, u8), String)], spot: Option<Spot>, char: char) -> bool {
    fields.iter().any(|((surface, field), text)| {
        spot == Some(Spot::Field(*surface, *field)) && text.contains(char)
    })
}

impl Ghost {
    /// One field: every character there was typed there, in this order, and
    /// one that is missing was deleted or is on its way.
    pub(super) fn check_field(
        &mut self,
        spot: Spot,
        text: &str,
        way: Way,
        faults: &mut Vec<Fault>,
    ) {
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
