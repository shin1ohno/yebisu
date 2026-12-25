//! UIKit's Korean input source as recorded (docs/uikit-facts.md F23, F50): it
//! marks nothing. With the next key it takes the open syllable back from the
//! document and inserts a longer one. Two letters make a syllable here.
use crate::{
    ghost::Fault,
    letters::{but_last, syllable},
    machine::{Machine, Out},
    sim::{Event, Sim, stroke},
    step::{Key, Source},
    uikit::Job,
};

const SYLLABLE: usize = 2;
/// UIKit remembers the whole word. More than this makes the states endless.
const REMEMBERS: usize = 1;

impl<M: Machine> Sim<M> {
    /// Whether the input source works on a Korean syllable, now or once the
    /// letters before are typed.
    pub(crate) fn has_syllable(&self) -> bool {
        let open = &self.uikit.open;
        self.uikit.source == Source::Syllables
            && (self
                .uikit
                .queue
                .iter()
                .any(|job| matches!(job, Job::Letter(_)))
                || (!open.is_empty() && self.input.before_caret(&self.app).ends_with(open)))
    }

    pub(crate) fn deletes_coming(&self) -> bool {
        let mut queue = self.uikit.queue.iter();
        queue.any(|job| matches!(job, Job::Delete | Job::Declined))
    }

    pub(crate) fn type_syllable(
        &mut self,
        char: char,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let mut text = std::mem::take(&mut self.uikit.open);
        if text.chars().count() < SYLLABLE && !text.is_empty() {
            let old = syllable(&text);
            text.push(char);
            self.rewrite(&old, &syllable(&text), events, faults);
        } else {
            if !text.is_empty() {
                self.uikit.word.push(text);
                let more = self.uikit.word.len().saturating_sub(REMEMBERS);
                self.uikit.word.drain(..more);
            }
            text = char.into();
            let new = syllable(&text);
            self.uikit.read = self.reads() + &new;
            let out = self.input.insert(&self.app, false, &new);
            self.take(out, events, faults);
        }
        self.uikit.open = text;
    }

    /// Delete takes the last letter off the syllable. With none left UIKit
    /// goes on with the syllable before.
    pub(crate) fn shorten_syllable(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let mut text = std::mem::take(&mut self.uikit.open);
        let old = syllable(&text);
        let gone = text.pop();
        if text.is_empty() {
            self.uikit.read = but_last(&self.reads()).into();
            self.take_back(1, events, faults);
            text = self.uikit.word.pop().unwrap_or_default();
        } else {
            self.rewrite(&old, &syllable(&text), events, faults);
        }
        if let Some(gone) = gone {
            // Without a document of its own the program has it already.
            self.ghost.loosen(&gone.to_string());
        }
        if text.is_empty() {
            self.uikit.forget_word();
        }
        self.uikit.open = text;
    }

    /// The text before the caret as the app shows it.
    fn reads(&self) -> String {
        Machine::before_caret(&*self.input, &self.app)
    }

    /// UIKit puts `new` in place of the syllable `old`. It goes by position and
    /// not by what stands there: with a character before the syllable it
    /// selects both, always, and inserts that one again in a call of its own
    /// (docs/uikit-facts.md F23).
    fn rewrite(&mut self, old: &str, new: &str, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let before: Vec<char> = self.reads().chars().collect();
        // One character, but for letters of the page that make none.
        let width = old.chars().count();
        let kept: String = before
            .iter()
            .take(before.len().saturating_sub(width))
            .collect();
        self.uikit.read = format!("{kept}{new}");
        self.take_back(width + 1, events, faults);
        if let Some(first) = kept.chars().next_back() {
            let out = self.input.insert(&self.app, false, &first.to_string());
            self.take(out, events, faults);
        }
        let out = self.input.insert(&self.app, false, new);
        self.take(out, events, faults);
    }

    /// UIKit selects at most `count` characters before the caret and deletes
    /// them. Where nothing stands there it deletes all the same (F50, F52),
    /// and herdr-uikit sends the Delete key.
    fn take_back(&mut self, count: usize, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let there = self.reads().chars().count().min(count);
        let out = if there > 0 {
            self.input.erase(&self.app, there)
        } else {
            let delete = stroke(Key::Delete, ' ');
            let (_, mut out) = self.input.key_down(&self.app, &delete, false);
            out.extend(self.input.key_up(&self.app, &delete.key));
            out
        };
        self.take(out, events, faults);
    }

    pub(crate) fn erase_before_caret(&mut self, pressed: bool) -> Vec<Out> {
        let marked = !self.input.marked(&self.app).is_empty();
        let composes = self.uikit.source == Source::Composing;
        let programs = self.app.top().is_none() && !marked && !self.waits_unmarked();
        if programs && !pressed {
            // Held down it may find what the program has, or nothing.
            self.expect_key("backspace", self.app.cursor(), false);
            self.ghost.loosen_last();
        } else if programs && !composes {
            // The program has it, and is told to delete it.
            let cursor = self.app.cursor();
            self.expect_key("backspace", cursor, false);
            self.before_the_rest();
        }
        let before = self.input.before_caret(&self.app);
        if before.is_empty() {
            return Vec::new();
        }
        let out = self.input.erase(&self.app, 1);
        let after = self.input.before_caret(&self.app);
        let gone = before.strip_prefix(after.as_str()).unwrap_or_default();
        self.ghost.loosen(gone);
        out
    }

    /// UIKit was told. It goes on with a syllable if the text before the caret
    /// is what its own calls made of it (docs/uikit-facts.md F10, F26).
    pub(crate) fn close_syllable(&mut self) {
        if self.text_moved() {
            self.uikit.forget_word();
        }
    }

    /// The text before the caret is not what UIKit left there with its
    /// syllable.
    pub(crate) fn text_moved(&self) -> bool {
        !self.uikit.open.is_empty() && self.reads() != self.uikit.read
    }

    /// The terminal shows text that waits and is not marked.
    pub(crate) fn waits_unmarked(&self) -> bool {
        !self.input.waiting().is_empty()
    }

    /// It goes out with the next key.
    pub(crate) fn waits_for_a_key(&self) -> bool {
        if self.app.hardware && self.input.accent_waits() {
            return self.uikit.queue.is_empty() && self.uikit.down.is_empty();
        }
        self.uikit.responder
            && self.uikit.queue.is_empty()
            && self.uikit.down.is_empty()
            && self.waits_unmarked()
    }
}
