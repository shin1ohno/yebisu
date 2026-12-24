//! L1: the radio rows of the Input page (six, Q7, and predicted echo's) and
//! the Connection page (Return, q7). Each row is a two-way choice over one
//! `Values` field; the labels are the canvas text (`Settings.dc.html`), and
//! predicted echo's come from `i18n::typing`.
use crate::{i18n::typing::SETTING, settings::Values};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    OptionKey,
    CommandKey,
    ShortcutPriority,
    JapaneseCandidates,
    TypingAtOnce,
    StartSelection,
    Copy,
    Return,
}

/// The Input page's rows, in canvas order.
pub(crate) const INPUT: [Choice; 7] = [
    Choice::OptionKey,
    Choice::CommandKey,
    Choice::ShortcutPriority,
    Choice::JapaneseCandidates,
    Choice::TypingAtOnce,
    Choice::StartSelection,
    Choice::Copy,
];

pub(crate) const HARDWARE_KEYBOARD: &[Choice] = INPUT.split_at(5).0;
pub(crate) const SELECTION: &[Choice] = INPUT.split_at(5).1;

/// The Connection page's rows.
pub(crate) const CONNECTION: [Choice; 1] = [Choice::Return];

impl Choice {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::OptionKey => "option-key",
            Self::CommandKey => "command-key",
            Self::ShortcutPriority => "shortcut-priority",
            Self::JapaneseCandidates => "japanese-candidates",
            Self::TypingAtOnce => "typing-at-once",
            Self::StartSelection => "start-selection",
            Self::Copy => "copy",
            Self::Return => "return",
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::OptionKey => "Option key",
            Self::CommandKey => "Command key",
            Self::ShortcutPriority => "Shortcut priority",
            Self::JapaneseCandidates => "Japanese candidates",
            Self::TypingAtOnce => &SETTING.title,
            Self::StartSelection => "Start a selection",
            Self::Copy => "Copy",
            Self::Return => "Return",
        }
    }

    pub(crate) fn detail(self) -> &'static str {
        match self {
            Self::OptionKey => "Native types characters; Alt sends Alt to the terminal.",
            Self::CommandKey => "Local keeps ⌘ for iPad shortcuts; Ctrl sends ⌘ chords as Control.",
            Self::ShortcutPriority => {
                "With Command as Ctrl, choose whether ⌘ chords run app actions first."
            }
            Self::JapaneseCandidates => "Where the conversion window opens.",
            Self::TypingAtOnce => &SETTING.detail,
            Self::StartSelection => "Default: drag on the terminal, as in other iPad apps.",
            Self::Copy => "Default: copy with the edit bar or ⌘C.",
            Self::Return => "When the app returns, reconnect automatically or wait for a tap.",
        }
    }

    /// The labels for `false` and `true`.
    pub(crate) fn labels(self) -> [&'static str; 2] {
        match self {
            Self::OptionKey => ["Native", "Alt"],
            Self::CommandKey => ["Local", "Ctrl"],
            Self::ShortcutPriority => ["App", "Terminal"],
            Self::JapaneseCandidates => ["At the clause", "At the caret"],
            Self::TypingAtOnce => [&SETTING.off, &SETTING.on],
            // `drag_select` is true for Drag, so Drag is the `true` label.
            Self::StartSelection => ["Double tap", "Drag"],
            Self::Copy => ["Manual", "On selection"],
            Self::Return => ["Tap", "Automatic"],
        }
    }

    pub(crate) fn options(self) -> [(bool, &'static str); 2] {
        let [off, on] = self.labels();
        match self {
            Self::StartSelection => [(true, on), (false, off)],
            _ => [(false, off), (true, on)],
        }
    }

    pub(crate) const fn get(self, values: &Values) -> bool {
        match self {
            Self::OptionKey => values.option_alt,
            Self::CommandKey => values.command_control,
            Self::ShortcutPriority => super::keyboard::terminal_priority(values),
            Self::JapaneseCandidates => values.caret_anchor,
            Self::TypingAtOnce => values.typing_at_once,
            Self::StartSelection => values.drag_select,
            Self::Copy => values.copy_on_select,
            Self::Return => values.reconnect_automatic,
        }
    }

    pub(crate) fn set(self, values: &mut Values, value: bool) {
        match self {
            Self::OptionKey => values.option_alt = value,
            Self::CommandKey => values.command_control = value,
            Self::ShortcutPriority => {
                super::keyboard::set_terminal_priority(values, value);
            }
            Self::JapaneseCandidates => values.caret_anchor = value,
            Self::TypingAtOnce => values.typing_at_once = value,
            Self::StartSelection => values.drag_select = value,
            Self::Copy => values.copy_on_select = value,
            Self::Return => values.reconnect_automatic = value,
        }
    }
}
