//! L1: the radio rows of the Input page (six, Q7) and the Connection page
//! (Return, q7). Each row is a two-way choice over one `Values` field; the
//! labels are the canvas text (`Settings.dc.html`).
use crate::settings::Values;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    OptionKey,
    CommandKey,
    ShortcutPriority,
    JapaneseCandidates,
    StartSelection,
    Copy,
    Return,
    IdleShell,
    CursorBlink,
    TerminalText,
    PageKeys,
    TerminalTap,
    OpenSidebar,
    WorkingAgents,
}

/// The Input page's rows, in canvas order.
pub(crate) const INPUT: [Choice; 6] = [
    Choice::OptionKey,
    Choice::CommandKey,
    Choice::ShortcutPriority,
    Choice::JapaneseCandidates,
    Choice::StartSelection,
    Choice::Copy,
];

pub(crate) const HARDWARE_KEYBOARD: &[Choice] = INPUT.split_at(4).0;
pub(crate) const SELECTION: &[Choice] = INPUT.split_at(4).1;

/// The Input page's rows for scrolling and touch, after those.
pub(crate) const TOUCH: [Choice; 2] = [Choice::PageKeys, Choice::TerminalTap];

/// The Sidebar page's rows, after its density.
pub(crate) const SIDEBAR: [Choice; 2] = [Choice::OpenSidebar, Choice::WorkingAgents];

/// The Connection page's rows.
pub(crate) const CONNECTION: [Choice; 1] = [Choice::Return];

/// The Sidebar page's rows under the board's density.
pub(crate) const CLOSING: [Choice; 1] = [Choice::IdleShell];

/// The Display page's rows, after the font's.
pub(crate) const DISPLAY: [Choice; 2] = [Choice::CursorBlink, Choice::TerminalText];

impl Choice {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::OptionKey => "option-key",
            Self::CommandKey => "command-key",
            Self::ShortcutPriority => "shortcut-priority",
            Self::JapaneseCandidates => "japanese-candidates",
            Self::StartSelection => "start-selection",
            Self::Copy => "copy",
            Self::Return => "return",
            Self::IdleShell => "idle-shell",
            Self::CursorBlink => "cursor-blink",
            Self::TerminalText => "terminal-text",
            Self::PageKeys => "page-keys",
            Self::TerminalTap => "terminal-tap",
            Self::OpenSidebar => "open-sidebar",
            Self::WorkingAgents => "working-agents",
        }
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::OptionKey => "Option key",
            Self::CommandKey => "Command key",
            Self::ShortcutPriority => "Shortcut priority",
            Self::JapaneseCandidates => "Japanese candidates",
            Self::StartSelection => "Start a selection",
            Self::Copy => "Copy",
            Self::Return => "Return",
            Self::IdleShell => "Close an idle shell",
            Self::CursorBlink => "Cursor blinking",
            Self::TerminalText => "Terminal text",
            Self::PageKeys => "Page Up and Page Down",
            Self::TerminalTap => "Tap with the keyboard open",
            Self::OpenSidebar => "Open sidebar",
            Self::WorkingAgents => "Working agents",
        }
    }

    pub(crate) const fn detail(self) -> &'static str {
        match self {
            Self::OptionKey => "Native types characters; Alt sends Alt to the terminal.",
            Self::CommandKey => "Local keeps ⌘ for iPad shortcuts; Ctrl sends ⌘ chords as Control.",
            Self::ShortcutPriority => {
                "With Command as Ctrl, choose whether ⌘ chords run app actions first."
            }
            Self::JapaneseCandidates => "Where the conversion window opens.",
            Self::StartSelection => "Default: drag on the terminal, as in other iPad apps.",
            Self::Copy => "Default: copy with the edit bar or ⌘C.",
            Self::Return => "When the app returns, reconnect automatically or wait for a tap.",
            Self::IdleShell => "Closing anything that runs always asks first.",
            Self::CursorBlink => "A program that asks for a steady cursor still gets one.",
            Self::TerminalText => {
                "Hidden keeps colors and the cursor, for sharing the screen while agents work."
            }
            Self::OpenSidebar => "Over terminals keeps their size, also in a narrow window.",
            Self::WorkingAgents => "A turning ring stays still with Reduce Motion.",
            Self::PageKeys => {
                "Full-screen and mouse programs always get these keys. Shift sends them too."
            }
            Self::TerminalTap => {
                "Hide gives the terminal the whole window; the next tap types again."
            }
        }
    }

    /// The labels for `false` and `true`.
    pub(crate) const fn labels(self) -> [&'static str; 2] {
        match self {
            Self::OptionKey => ["Native", "Alt"],
            Self::CommandKey => ["Local", "Ctrl"],
            Self::ShortcutPriority => ["App", "Terminal"],
            Self::JapaneseCandidates => ["At the clause", "At the caret"],
            // `drag_select` is true for Drag, so Drag is the `true` label.
            Self::StartSelection => ["Double tap", "Drag"],
            Self::Copy => ["Manual", "On selection"],
            Self::Return => ["Tap", "Automatic"],
            Self::IdleShell => ["At once", "Ask first"],
            Self::CursorBlink => ["Off", "On"],
            Self::TerminalText => ["Shown", "Hidden"],
            Self::OpenSidebar => ["Beside terminals", "Over terminals"],
            Self::WorkingAgents => ["Still dot", "Turning ring"],
            Self::PageKeys => ["To the program", "Scroll history"],
            Self::TerminalTap => ["Keep keyboard", "Hide keyboard"],
        }
    }

    pub(crate) const fn options(self) -> [(bool, &'static str); 2] {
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
            Self::StartSelection => values.drag_select,
            Self::Copy => values.copy_on_select,
            Self::Return => values.reconnect_automatic,
            Self::IdleShell => values.ask_idle_shell,
            Self::CursorBlink => values.terminal_look.cursor_blink,
            Self::TerminalText => values.terminal_look.text_hidden,
            Self::PageKeys => values.feel.page_keys_scroll,
            Self::OpenSidebar => values.sidebar_look.opens_over,
            Self::WorkingAgents => values.sidebar_look.working_turns,
            Self::TerminalTap => values.feel.tap_hides_keyboard,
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
            Self::StartSelection => values.drag_select = value,
            Self::Copy => values.copy_on_select = value,
            Self::Return => values.reconnect_automatic = value,
            Self::IdleShell => values.ask_idle_shell = value,
            Self::CursorBlink => values.terminal_look.cursor_blink = value,
            Self::TerminalText => values.terminal_look.text_hidden = value,
            Self::PageKeys => values.feel.page_keys_scroll = value,
            Self::OpenSidebar => values.sidebar_look.opens_over = value,
            Self::WorkingAgents => values.sidebar_look.working_turns = value,
            Self::TerminalTap => values.feel.tap_hides_keyboard = value,
        }
    }
}
