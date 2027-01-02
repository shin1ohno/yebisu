//! `textWillChange:` and `textDidChange:` as recorded. The app tells UIKit in
//! its block on the main queue, more than once if it has to.
use crate::{
    ghost::Fault,
    machine::{Machine, Quiet},
    sim::{Event, Sim},
    step::{Source, Tongue},
    uikit::{Route, Timing},
};

impl<M: Machine> Sim<M> {
    /// The app's block on the main queue.
    pub(crate) fn block(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        let mut did = Quiet::Ran;
        let mut delivered = false;
        if self.input.drains() {
            did = Quiet::Delivered;
            self.uikit.dropped = false;
            delivered = self.uikit.timing == Timing::Pad && self.uikit.types();
            self.tell(events, faults);
        }
        let document = self.document();
        let shown = self.shown();
        let out = self.input.quiet(&self.app, did);
        self.took_whole(&shown);
        self.take(out, events, faults);
        if self.input.tells() {
            // Right behind one that delivered text, a second one does not end
            // a composition that the document shows unchanged (F73).
            let shows = !document.1.is_empty();
            let goes_on = delivered && shows && self.document() == document;
            if !(goes_on && self.app.tongue == Tongue::Japanese) {
                self.tell(events, faults);
            }
        }
    }

    /// The text UIKit reads, and what of it is marked.
    fn document(&self) -> (String, String) {
        let read = Machine::before_caret(&*self.input, &self.app);
        (read, Machine::marked(&*self.input, &self.app))
    }

    /// The app tells UIKit once that its text changed. The numbers F name
    /// recordings in docs/uikit-facts.md.
    pub(crate) fn tell(&mut self, events: &mut Vec<Event>, faults: &mut Vec<Fault>) {
        if self.uikit.timing == Timing::Pad && self.uikit.types() {
            // UIKit delivers every pending key before the call returns, in
            // order, and reads the text that the app shows now (F7, F8, F59).
            self.drain(events, faults);
            // A marked composition outlives it (F12). A Korean syllable does
            // not (F10).
            if self.uikit.source == Source::Syllables {
                self.uikit.forget_word();
            }
        } else if !self.uikit.has_key() {
            // With nothing pending a composition ends without a callback (F9),
            // and a syllable if the text before the caret is another (F10).
            self.uikit.ends_word(self.uikit.whole);
            self.close_syllable();
        }
        // The repeats of a key that UIKit has stop until another key is
        // pressed (F60).
        let has = |route| route == Route::UiKit;
        if self.repeating().is_some_and(|down| has(down.route)) {
            self.uikit.repeating = None;
        }
    }
}
