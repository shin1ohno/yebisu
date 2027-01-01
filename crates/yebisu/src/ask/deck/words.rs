//! The owner's own words, kept with the question and what they are for until
//! its answer is taken. The text field only edits them: closing it, another
//! card or a new text of the same question loses none, and as long as some
//! wait, nothing that would leave them behind is sent.
use super::{Deck, Key, Target};

impl Deck {
    /// The question on the screen, whatever it says.
    fn question_on_screen(&self) -> Option<(String, String)> {
        let item = self.current()?;
        Some((item.host().to_owned(), item.drawn()?.id.clone()))
    }

    /// The owner's words for `target` of the question on the screen, exactly
    /// as they were typed.
    pub(super) fn words_of(&self, target: &Target) -> &str {
        self.question_on_screen()
            .and_then(|question| self.words.get(&question)?.get(target))
            .map_or("", String::as_str)
    }

    /// Words for the question on the screen wait to be sent.
    pub(crate) fn has_words(&self) -> bool {
        let question = self.question_on_screen();
        let words = question.and_then(|question| self.words.get(&question));
        words.is_some_and(|words| words.values().any(|words| !words.trim().is_empty()))
    }

    /// What the owner's words that wait are for, other than `but`: a choice
    /// before a question.
    pub(super) fn waiting_words(&self, but: Option<&Target>) -> Option<Target> {
        let kept = self.words.get(&self.question_on_screen()?)?;
        let waiting = kept
            .iter()
            .filter(|(target, words)| Some(*target) != but && !words.trim().is_empty());
        let choice = |target: &&Target| matches!(target, Target::Choice(_));
        let all = waiting.map(|(target, _)| target).collect::<Vec<_>>();
        let first = all.iter().copied().find(choice);
        first.or(all.first().copied()).cloned()
    }

    pub(super) fn put_words(&mut self, target: &Target, words: &str) {
        let Some(question) = self.question_on_screen() else {
            return;
        };
        if words.trim().is_empty() {
            if let Some(kept) = self.words.get_mut(&question) {
                kept.remove(target);
            }
        } else {
            let kept = self.words.entry(question).or_default();
            kept.insert(target.clone(), words.to_owned());
        }
    }

    /// What stands in the text field, before anything is done with it.
    pub(crate) fn type_words(&mut self, words: &str) {
        if let Some(target) = self.draft.typing.clone() {
            self.put_words(&target, words);
        }
    }

    /// The card and the target the text field is open for, with its words.
    pub(crate) fn typing(&self) -> Option<(Key, Target, String)> {
        let target = self.draft.typing.clone()?;
        let question = self.question_on_screen()?;
        let words = self.words.get(&question).and_then(|kept| kept.get(&target));
        let words = words.cloned().unwrap_or_default();
        Some((self.current()?.key.clone(), target, words))
    }
}
