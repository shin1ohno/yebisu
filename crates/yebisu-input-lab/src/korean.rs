//! UIKit's Korean input source as recorded (docs/uikit-facts.md F14): it
//! marks nothing. With the next key it takes the open syllable back from the
//! document and inserts a longer one. Two letters make a syllable here.
use crate::{
    ghost::Fault,
    letters::syllable,
    machine::{Machine, Out},
    sim::{Event, Sim, stroke},
    step::{Key, Source},
    uikit::Job,
};

const SYLLABLE: usize = 2;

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
        let mut text = String::new();
        if self.uikit.open.chars().count() < SYLLABLE && !self.uikit.open.is_empty() {
            text = std::mem::take(&mut self.uikit.open);
            self.take_back(&text, events, faults);
        }
        text.push(char);
        let out = self.input.insert(&self.app, false, &syllable(&text));
        self.take(out, events, faults);
        self.uikit.open = text;
    }

    /// Delete takes the last letter off the syllable.
    pub(crate) fn shorten_syllable(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let mut text = std::mem::take(&mut self.uikit.open);
        self.take_back(&text, events, faults);
        if let Some(gone) = text.pop() {
            // Without a document of its own the program has it already.
            self.ghost.loosen(&gone.to_string());
        }
        if !text.is_empty() {
            let out = self.input.insert(&self.app, false, &syllable(&text));
            self.take(out, events, faults);
        }
        self.uikit.open = text;
    }

    /// UIKit selects what it inserted and deletes it. Where it does not find
    /// it, herdr-uikit sends the Delete key.
    fn take_back(&mut self, text: &str, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let there = self.input.before_caret(&self.app).ends_with(text);
        let out = if there {
            self.input.erase(&self.app, text.chars().count())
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
        let out = self.input.erase(&self.app, 1);
        let after = self.input.before_caret(&self.app);
        let gone = before.strip_prefix(after.as_str()).unwrap_or_default();
        self.ghost.loosen(gone);
        out
    }

    /// UIKit was told. It goes on with a syllable that is still where it was
    /// (docs/uikit-facts.md F10).
    pub(crate) fn close_syllable(&mut self) {
        let before = self.input.before_caret(&self.app);
        if !before.ends_with(&self.uikit.open) {
            self.uikit.open.clear();
        }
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
