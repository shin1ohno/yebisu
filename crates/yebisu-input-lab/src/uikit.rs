//! UIKit's half: the input source, the first responder and the main queue.
//! It follows the routing rules of herdr-uikit and the assumptions listed in
//! docs/input-core.md. scripts/ios/uikit-probe is to record the real thing;
//! until it has run, the assumptions are only that.
use std::collections::VecDeque;

use crate::{
    app::Spot,
    step::{Key, Source, Step},
};

/// How far a press is from its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Timing {
    /// The text comes inside the press. No system does this; it is kept to
    /// tell faults of timing from others.
    AtOnce,
    /// As recorded on an iPad (docs/uikit-facts.md): text of a key comes
    /// from a queue of UIKit's own, some time after the press and after
    /// blocks queued in it. Return and Escape end a composition at once, a
    /// dead key marks its accent at once. Telling UIKit of a change, or
    /// resigning, makes it deliver what it holds.
    #[default]
    Pad,
    /// As `Pad`, with more keys ahead of their text and longer words. Too many
    /// orders to try them all. A simulation that starts with it has `Pad` and
    /// `deep`.
    Fast,
    /// As `Pad`, after a stall: several key events come before the main queue
    /// runs. A simulation that starts with it has `Pad` and `stalled`.
    Stalled,
    /// The text comes from a block on the main queue, as in an iPad app on
    /// a Mac. Each key event finds the main queue empty.
    Queued,
}

impl Timing {
    /// herdr-uikit holds Control chords back itself, as in an iPad app on a
    /// Mac.
    pub fn is_mac(self) -> bool {
        matches!(self, Self::Queued)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Job {
    /// A letter the input source has to type.
    Letter(char),
    /// An accent the layout holds back.
    Accent(char),
    /// A letter whose text has the accent of the dead key before it.
    Accented(char),
    Return,
    Escape,
    Space,
    /// A comma that accepts what is composed.
    Comma,
    Delete,
    /// A Delete that was offered to the app and that the app left to UIKit.
    Declined,
    /// A Delete that UIKit has, held down. Known loss: where the text the app
    /// shows UIKit ends, herdr-uikit finds nothing to delete and tells nobody.
    Again,
    /// The Delete key of the software keyboard.
    Tapped,
    /// Its Return key.
    TappedReturn,
    /// A Control chord, which herdr-uikit holds back behind typed text.
    Chord(Key),
    ChordUp(Key),
    /// The app's marker.
    Marker,
}

/// Who a key press went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    App,
    UiKit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Down {
    pub key: Key,
    pub char: char,
    pub route: Route,
    /// Where it went down, while that place still shows the cursor.
    pub spot: Option<Spot>,
    /// Where it went down.
    pub began: Option<Spot>,
    /// It used up a latched Control.
    pub control: bool,
    /// It typed the accent of a dead key as well.
    pub accented: bool,
    /// What its press does is not judged (E4, E7, E11).
    pub excused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiKit {
    pub timing: Timing,
    pub source: Source,
    /// The composition as the input source has it.
    pub marked: String,
    /// A Delete shortened it: all of it was converted before.
    pub whole: bool,
    /// The word that ended last, if keys typed it and none was pressed since.
    /// Its candidates can still come, and mark it once more (F78).
    pub done: String,
    /// All of that word was converted.
    pub done_whole: bool,
    /// The composition has changed, and its new candidates did not come yet.
    pub renews: bool,
    /// A key typed the last letter of the composition, and no touch.
    pub by_key: bool,
    /// The input source, and whether a keyboard is attached, as the app saw
    /// them last.
    pub seen: (Source, bool),
    /// The Delete that repeats took back a letter that had not arrived.
    pub undid: bool,
    /// The person took the composition back with the press of this Escape.
    pub taken: bool,
    /// A repeat was on its way when a key was pressed that edits or ends the
    /// composition. Until that is over, what such a key does is not judged.
    pub unsure: bool,
    /// UIKit dropped a Space (F86), and the core counts it until its block
    /// makes UIKit deliver. What a key for the composition does is not judged.
    pub dropped: bool,
    /// The text of a repeat came behind the press of the next letter, and the
    /// core took it for that letter's: it counts one too few (L20).
    pub short: bool,
    /// The text on its way is a repeat's.
    pub repeated: bool,
    /// The Korean syllable it inserted last and still works on.
    pub open: String,
    /// The syllables of the same word before it, by their letters. A Delete
    /// that takes the last letter of one goes on with the one before.
    pub word: Vec<String>,
    /// Where that word was typed.
    pub word_spot: Option<Spot>,
    /// The text before the caret as its own calls should have left it, with
    /// the word at the end. Empty without a word.
    pub read: String,
    pub accent: Option<char>,
    /// Where that accent was typed.
    pub accent_spot: Option<Spot>,
    /// That place is gone. One that opens again is another.
    pub accent_astray: bool,
    /// The key translation of an iPad holds an accent for the next key,
    /// whatever that is and wherever the cursor is then.
    pub dead: bool,
    /// A touch has typed that accent already. The key translation does not
    /// know, and nobody waits for it.
    pub spent: bool,
    /// An accent key went down and the main queue has not run since. A person
    /// does not press two in that time.
    pub accented: bool,
    /// UIKit heard of a change from a frame, with the app's block still on
    /// the main queue.
    pub told_early: bool,
    /// Key events do not wait for the app's block on the main queue.
    pub stalled: bool,
    pub deep: bool,
    /// The place changed while something was on the main queue of a Mac. Not
    /// more than that fits in one turn of it.
    pub moved: bool,
    /// Letters on their way whose composition a Return or an Escape behind
    /// them ends: the next key finds none.
    pub ended: String,
    /// Several keys are down, or were since one was.
    pub mixed: bool,
    /// A repeat of a held key is on its way.
    pub again: bool,
    pub queue: VecDeque<Job>,
    /// The text view is first responder.
    pub responder: bool,
    /// The app asked for it since it last was.
    pub wanted: bool,
    /// The last answer to `accepts_text_input`.
    pub accepted: bool,
    /// The person hid the software keyboard.
    pub hidden: bool,
    /// The app waits to hear that UIKit knows of its text change.
    pub tell: bool,
    /// The person did something since. The next frame is at most 1/60 s
    /// away, so a second thing comes after it.
    pub overdue: bool,
    pub down: Vec<Down>,
    /// The key that repeats: the last one pressed, while it is down.
    pub repeating: Option<Key>,
}

impl UiKit {
    pub fn new(timing: Timing) -> Self {
        let stalled = timing == Timing::Stalled;
        let deep = timing == Timing::Fast;
        Self {
            timing: if stalled || deep { Timing::Pad } else { timing },
            stalled,
            deep,
            source: Source::Plain,
            marked: String::new(),
            whole: false,
            done: String::new(),
            done_whole: false,
            renews: false,
            by_key: false,
            seen: (Source::Plain, true),
            undid: false,
            taken: false,
            unsure: false,
            dropped: false,
            short: false,
            repeated: false,
            open: String::new(),
            word: Vec::new(),
            word_spot: None,
            read: String::new(),
            accent: None,
            accent_spot: None,
            accent_astray: false,
            dead: false,
            spent: false,
            accented: false,
            told_early: false,
            moved: false,
            ended: String::new(),
            mixed: false,
            again: false,
            queue: VecDeque::new(),
            responder: true,
            wanted: false,
            accepted: true,
            hidden: false,
            tell: false,
            overdue: false,
            down: Vec::new(),
            repeating: None,
        }
    }
    /// Whether Return or Delete ends or shortens a composition, now or once
    /// the letters before it are typed.
    pub fn accepts_control(&self) -> bool {
        !self.marked.is_empty() || (self.source == Source::Composing && self.types())
    }
    /// A composition is over. What it was may come once more.
    pub fn ends_word(&mut self, whole: bool) {
        let text = std::mem::take(&mut self.marked);
        let again = self.by_key && self.timing == Timing::Pad;
        if !text.is_empty() {
            self.done = if again { text } else { String::new() };
            self.done_whole = again && whole;
        }
    }
    pub fn forget_done(&mut self) {
        self.done.clear();
        self.done_whole = false;
    }
    /// Whether a word that is over can come once more. After the next key it
    /// does not.
    pub fn marks_again(&self) -> bool {
        self.responder && !self.done.is_empty() && self.marked.is_empty() && !self.types()
    }
    /// What the main queue does next when nothing else happens.
    pub fn next_turn(&self) -> Step {
        if self.timing == Timing::Pad && !self.types() {
            Step::Quiet
        } else {
            Step::Turn
        }
    }
    /// The next letter begins a syllable, whatever stands before it.
    pub fn forget_word(&mut self) {
        self.open.clear();
        self.word.clear();
        self.word_spot = None;
        self.read.clear();
    }
    /// herdr-uikit gave UIKit a Delete that is still down: what UIKit deletes
    /// now is for that press, and is not offered to the app as a key.
    pub fn has_delete_down(&self) -> bool {
        let mut down = self.down.iter();
        down.any(|down| down.key == Key::Delete && down.route == Route::UiKit)
    }
    /// Whether the text of a letter is still to come.
    pub fn has_letters(&self) -> bool {
        self.queue.iter().any(|job| matches!(job, Job::Letter(_)))
    }
    /// Whether a key waits on the main queue.
    pub fn types(&self) -> bool {
        self.queue.iter().any(|job| *job != Job::Marker)
    }
    /// Whether UIKit itself has a key it has not finished. A Control chord
    /// that waits, and its release, are in herdr-uikit's queue (`key_queue.rs`).
    pub fn has_key(&self) -> bool {
        let forks = |job: &Job| matches!(job, Job::Marker | Job::Chord(_) | Job::ChordUp(_));
        !self.queue.iter().all(forks)
    }
    /// Text still on its way out of UIKit. What it has marked is not: the
    /// app was told of it.
    pub fn holds(&self) -> String {
        let mut text: String = self.accent.into_iter().collect();
        for job in &self.queue {
            if let Job::Letter(char) | Job::Accent(char) | Job::Accented(char) = job {
                text.push(*char);
            }
            // What they type.
            match job {
                Job::Space => text.push(' '),
                Job::Comma => text.push(','),
                _ => {}
            }
        }
        text
    }
}
