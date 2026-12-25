//! UIKit's Korean input source as recorded (docs/uikit-facts.md F14): it
//! marks nothing. With the next key it takes the open syllable back from the
//! document and inserts a longer one. Two letters make a syllable here.
use crate::{
    ghost::Fault,
    letters::syllable,
    machine::Machine,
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
        self.uikit.responder
            && self.uikit.queue.is_empty()
            && self.app.hardware
            && self.uikit.down.is_empty()
            && self.waits_unmarked()
    }
}
