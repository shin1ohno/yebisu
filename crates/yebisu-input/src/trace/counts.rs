//! How often something happened that a device is to report: static names and
//! numbers that stop at their largest value.
use crate::effect::Why;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Counted {
    /// Something typed was refused aloud.
    Refused(Why),
    /// UIKit had been told and had nothing for a press it was given, and its
    /// text came after that (assumption A2).
    TextAfterTold,
    /// A key came before the block of `Effect::AskQuiet` (assumption A4).
    KeyBeforeBlock,
    /// UIKit marked a composition again whose place was left.
    CameBack,
    /// The place took text and the text view was not first responder any
    /// more, so the app asks for it.
    AskedBack,
    /// Text for which no press was waiting. Each letter of the software
    /// keyboard is one.
    Unasked,
    /// Text that was taken for old, and went nowhere.
    Dropped,
}

impl Counted {
    pub const ALL: [Self; 12] = [
        Self::Refused(Why::NoCursor),
        Self::Refused(Why::TerminalGone),
        Self::Refused(Why::SwitchFailed),
        Self::Refused(Why::FieldClosed),
        Self::Refused(Why::FieldRefused),
        Self::Refused(Why::QueueFull),
        Self::TextAfterTold,
        Self::KeyBeforeBlock,
        Self::CameBack,
        Self::AskedBack,
        Self::Unasked,
        Self::Dropped,
    ];
    /// The diagnostics code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Refused(why) => why.code(),
            Self::TextAfterTold => "input_text_after_told",
            Self::KeyBeforeBlock => "input_key_before_block",
            Self::CameBack => "input_composition_came_back",
            Self::AskedBack => "input_responder_asked_back",
            Self::Unasked => "input_text_unasked",
            Self::Dropped => "input_text_dropped",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Counts([u32; Counted::ALL.len()]);

impl Counts {
    pub fn add(&mut self, what: Counted, times: u32) {
        for (count, one) in self.0.iter_mut().zip(Counted::ALL) {
            if one == what {
                *count = count.saturating_add(times);
            }
        }
    }
    pub fn get(&self, what: Counted) -> u32 {
        self.iter()
            .find(|(one, _)| *one == what)
            .map_or(0, |(_, count)| count)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Counted, u32)> {
        Counted::ALL.into_iter().zip(self.0)
    }
}
