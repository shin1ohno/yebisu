//! The text of a field: what came into it with a call, what went, and
//! whether it stands in the order it was typed.
use yebisu_input::{FieldId, trace::word::Word};

use super::{
    super::{play::is_whole, stage::Spot},
    Call, Fault, Judge, Shown, State, Token, What,
};

impl Judge {
    /// The text of one field before and after a call.
    pub(super) fn compare(&mut self, call: &Call, field: FieldId, old: &Shown, new: &str) {
        let spot = Spot::Field(field.0);
        let mut left: Vec<char> = new.chars().collect();
        for char in old.text.chars() {
            if let Some(at) = left.iter().position(|one| *one == char) {
                left.remove(at);
                continue;
            }
            let excused = old.selected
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
        if self.moved.contains(&field) {
            // Where they stand does not say which came first.
            left.sort_by_key(|char| self.letter(*char).map(|token| token.last));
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
}
