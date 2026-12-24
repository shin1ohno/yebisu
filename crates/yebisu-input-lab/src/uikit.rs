//! UIKit's half: the input source, the first responder and the main queue.
//! It is drawn from the recordings in scripts/ios/uikit-probe and from the
//! routing rules of herdr-uikit; where they leave an order open, the
//! explorer tries every one.
use std::collections::VecDeque;

use crate::step::{Key, Source};

/// How far a press is from its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Timing {
    /// The text comes inside the press, as recorded on iPadOS.
    #[default]
    AtOnce,
    /// The text comes from a block on the main queue, as in an iPad app on
    /// a Mac.
    Queued,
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
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiKit {
    pub timing: Timing,
    pub source: Source,
    /// The composition as the input source has it.
    pub marked: String,
    pub accent: Option<char>,
    pub queue: VecDeque<Job>,
    /// The text view is first responder.
    pub responder: bool,
    /// The app asked for it since it last was.
    pub wanted: bool,
    /// The person hid the software keyboard.
    pub hidden: bool,
    /// The app waits to hear that UIKit knows of its text change.
    pub tell: bool,
    pub down: Vec<Down>,
}

impl UiKit {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            source: Source::Plain,
            marked: String::new(),
            accent: None,
            queue: VecDeque::new(),
            responder: true,
            wanted: false,
            hidden: false,
            tell: false,
            down: Vec::new(),
        }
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
