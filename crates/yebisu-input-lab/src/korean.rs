//! UIKit's Korean input source as recorded (docs/uikit-facts.md F23, F50): it
//! marks nothing. With the next key it takes the open syllable back from the
//! document and inserts a longer one. Two letters make a syllable here.
use yebisu_input::Answer;

use crate::{
    app::Spot,
    ghost::{Fault, What},
    letters::{but_last, letters, syllable},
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

    pub(crate) fn type_syllable(
        &mut self,
        char: char,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        self.uikit.word_spot = if self.ghost.is_void(char) {
            None
        } else {
            self.ghost.spot_of(char).or(self.uikit.word_spot)
        };
        let open = self.uikit.open.chars().count();
        self.ghost
            .joined(char, open == 0 || open >= SYLLABLE, faults);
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
    pub(crate) fn shorten_syllable(
        &mut self,
        job: Job,
        events: &mut Vec<Event>,
        faults: &mut Vec<Fault>,
    ) {
        let mut text = std::mem::take(&mut self.uikit.open);
        let old = syllable(&text);
        text.pop();
        if text.is_empty() {
            self.uikit.read = but_last(&self.reads()).into();
            let out = self.delete_before_caret(job);
            self.take(out, events, faults);
            text = self.uikit.word.pop().unwrap_or_default();
        } else {
            let before = self.reads();
            let kept = but_last(&before).chars().next_back();
            self.typed_again(kept, &text);
            self.rewrite(&old, &syllable(&text), events, faults);
        }
        if text.is_empty() {
            self.uikit.forget_word();
        }
        self.uikit.open = text;
    }

    /// The program can have the syllable already, or gets it as soon as its
    /// terminal is there. Then the Delete takes it there, and what is `left` of
    /// it is typed again (F50), as is the character before it, which UIKit
    /// takes as well (F23).
    fn typed_again(&mut self, kept: Option<char>, left: &str) {
        let spot = self.uikit.word_spot;
        let there = match spot {
            Some(Spot::Terminal(term)) => self.app.alive(term),
            Some(Spot::Switch(_)) => true,
            _ => false,
        };
        if !there {
            return;
        }
        let kept = kept.map_or_else(String::new, |char| letters(&char.to_string()));
        let handed = self.input.handed();
        let arrived = |char| self.ghost.has_arrived(char, spot) || handed.contains(char);
        let again = !kept.is_empty() && kept.chars().all(arrived);
        let left: Vec<char> = left.chars().filter(|char| arrived(*char)).collect();
        if left.is_empty() {
            return;
        }
        if again {
            self.ghost.typed(What::Key("backspace"), spot);
        }
        for char in kept.chars().filter(|_| again).chain(left) {
            self.ghost.typed(What::Char(char), spot);
        }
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
            self.delete_backward(None)
        };
        self.take(out, events, faults);
    }

    /// Delete outside a composition: UIKit selects the character before the
    /// caret and deletes it, or deletes where there is none (F35).
    pub(crate) fn delete_before_caret(&mut self, job: Job) -> Vec<Out> {
        if self.reads().is_empty() {
            self.delete_backward(Some(job))
        } else {
            self.input.erase(&self.app, 1)
        }
    }

    /// `deleteBackward` with nothing selected and nothing before the caret.
    /// herdr-uikit offers the app the Delete key. The revision the old app has
    /// tells nobody while the key that UIKit got is still down.
    fn delete_backward(&mut self, job: Option<Job>) -> Vec<Out> {
        if self.uikit.has_delete_down() && !self.input.strict() {
            // Known loss, if the app was not asked about this Delete.
            if matches!(job, Some(Job::Delete | Job::Again)) {
                self.ghost.loosen_keys("backspace");
            }
            return Vec::new();
        }
        let delete = stroke(Key::Delete, ' ');
        let (answer, mut out) = self.input.key_down(&self.app, &delete, false);
        out.extend(self.input.key_up(&self.app, &delete.key));
        if answer == Answer::Pass && !self.reads().is_empty() {
            out.extend(self.input.erase(&self.app, 1));
        }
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
