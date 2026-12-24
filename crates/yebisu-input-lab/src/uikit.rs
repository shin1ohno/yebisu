//! UIKit's half: the input source, the first responder and the main queue.
//! It follows the routing rules of herdr-uikit and the assumptions listed in
//! docs/input-core.md. scripts/ios/uikit-probe is to record the real thing;
//! until it has run, the assumptions are only that.
use std::collections::VecDeque;

use crate::{
    app::Spot,
    step::{Key, Source},
};

/// How far a press is from its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Timing {
    /// The text comes inside the press: assumed of an iPad, not recorded.
    #[default]
    AtOnce,
    /// The text comes from a block on the main queue, as in an iPad app on
    /// a Mac. Each key event finds the main queue empty.
    Queued,
    /// As `Queued`, after a stall: several key events come before the main
    /// queue runs. herdr-uikit announces every press it hands to UIKit, which
    /// it does not do today.
    Announced,
}

impl Timing {
    pub fn is_late(self) -> bool {
        self != Self::AtOnce
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Job {
    /// A letter the input source has to type.
    Letter(char),
    /// An accent the layout holds back.
    Accent(char),
    Return,
    Escape,
    Delete,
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
    /// It used up a latched Control.
    pub control: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiKit {
    pub timing: Timing,
    pub source: Source,
    /// The composition as the input source has it.
    pub marked: String,
    pub accent: Option<char>,
    /// An accent key went down and the main queue has not run since. A person
    /// does not press two in that time.
    pub accented: bool,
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
        Self {
            timing,
            source: Source::Plain,
            marked: String::new(),
            accent: None,
            accented: false,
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
    /// Whether a key waits on the main queue.
    pub fn types(&self) -> bool {
        self.queue.iter().any(|job| *job != Job::Marker)
    }
    /// Text still on its way out of UIKit.
    pub fn holds(&self) -> String {
        let mut text = self.marked.clone();
        text.extend(self.accent);
        for job in &self.queue {
            if let Job::Letter(char) | Job::Accent(char) = job {
                text.push(*char);
            }
        }
        text
    }
}
