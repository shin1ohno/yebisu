//! L1: the radio rows of the Input page (nine and one), and the Connection page
//! (Return, q7). Each row is a two-way choice over one `Values` field; the
//! labels are the canvas text (`Settings.dc.html`).
use crate::settings::Values;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    OptionKey,
    CommandKey,
    ShortcutPriority,
    JapaneseCandidates,
    ControlV,
    StartSelection,
    Copy,
    AfterCopy,
    ClipboardReads,
    TypingPulse,
    Return,
    IdleShell,
    Pictures,
    KeyHints,
    PrefixRepeat,
    VimMoves,
    ControlJ,
    PaneShadow,
    CursorBlink,
    TerminalText,
    PageKeys,
    TerminalTap,
    OpenSidebar,
    WorkingAgents,
}

/// The Input page's rows, in canvas order.
pub(crate) const INPUT: [Choice; 9] = [
    Choice::OptionKey,
    Choice::CommandKey,
    Choice::ShortcutPriority,
    Choice::JapaneseCandidates,
    Choice::ControlV,
    Choice::StartSelection,
    Choice::Copy,
    Choice::AfterCopy,
    Choice::ClipboardReads,
];

pub(crate) const HARDWARE_KEYBOARD: &[Choice] = INPUT.split_at(5).0;
pub(crate) const SELECTION: &[Choice] = INPUT.split_at(5).1;

/// The Input page's last group.
pub(crate) const TYPING: [Choice; 1] = [Choice::TypingPulse];
/// The Shortcuts page's rows, over the list of keys.
pub(crate) const SHORTCUTS: [Choice; 4] = [
    Choice::KeyHints,
    Choice::PrefixRepeat,
    Choice::VimMoves,
    Choice::ControlJ,
];
/// The Input page's rows for scrolling and touch, after those.
pub(crate) const TOUCH: [Choice; 2] = [Choice::PageKeys, Choice::TerminalTap];

/// The Sidebar page's rows, after its density.
pub(crate) const SIDEBAR: [Choice; 2] = [Choice::OpenSidebar, Choice::WorkingAgents];

/// The Connection page's rows.
pub(crate) const CONNECTION: [Choice; 1] = [Choice::Return];

/// The Sidebar page's rows under the board's density.
pub(crate) const CLOSING: [Choice; 1] = [Choice::IdleShell];

/// The Display page's row for pictures, its last.
pub(crate) const TERMINAL: [Choice; 1] = [Choice::Pictures];
/// The Display page's rows about the panes of a split.
pub(crate) const PANES: [Choice; 1] = [Choice::PaneShadow];
/// The Display page's rows, after the font's.
pub(crate) const DISPLAY: [Choice; 2] = [Choice::CursorBlink, Choice::TerminalText];

impl Choice {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::OptionKey => "option-key",
            Self::CommandKey => "command-key",
            Self::ShortcutPriority => "shortcut-priority",
            Self::JapaneseCandidates => "japanese-candidates",
            Self::ControlV => "control-v",
            Self::StartSelection => "start-selection",
            Self::Copy => "copy",
            Self::TypingPulse => "typing-pulse",
            Self::AfterCopy => "after-copy",
            Self::ClipboardReads => "clipboard-reads",
            Self::Return => "return",
            Self::IdleShell => "idle-shell",
            Self::Pictures => "pictures",
            Self::KeyHints => "key-hints",
            Self::PrefixRepeat => "prefix-repeat",
            Self::VimMoves => "vim-moves",
            Self::ControlJ => "control-j",
            Self::PaneShadow => "pane-shadow",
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
            Self::ControlV => "Control-V in an agent",
            Self::StartSelection => "Start a selection",
            Self::Copy => "Copy",
            Self::TypingPulse => "Typing pulse",
            Self::AfterCopy => "After copying",
            Self::ClipboardReads => "Programs read the clipboard",
            Self::Return => "Return",
            Self::IdleShell => "Close an idle shell",
            Self::Pictures => "Pictures in Herdr 2 terminals",
            Self::KeyHints => "Shortcut hints",
            Self::PrefixRepeat => "After the Herdr prefix",
            Self::VimMoves => "Pane keys in Vim",
            Self::ControlJ => "Control-J",
            Self::PaneShadow => "Pane shadow",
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
            Self::ControlV => {
                "Paste sends what this iPad copied. Other programs always get the key."
            }
            Self::StartSelection => "Default: drag on the terminal, as in other iPad apps.",
            Self::Copy => "Default: copy with the edit bar or ⌘C.",
            Self::TypingPulse => "With several panes, light the frame of the one you type in.",
            Self::AfterCopy => "With Copy on selection: Clear lets you type at once.",
            Self::ClipboardReads => {
                "On Herdr 2, any program in a pane you see can then read what you copied."
            }
            Self::Return => "When the app returns, reconnect automatically or wait for a tap.",
            Self::IdleShell => "Closing anything that runs always asks first.",
            Self::Pictures => "Applies to a tab when it is opened again.",
            Self::KeyHints => "After a tap, the status bar shows the key that does the same.",
            Self::PrefixRepeat => {
                "Repeat keeps the prefix for half a second after a move or resize, so its key works again."
            }
            Self::VimMoves => {
                "Who gets the pane keys your Herdr config binds without the prefix while Vim runs. Herdr 2 only."
            }
            Self::ControlJ => "Some Japanese input methods switch to kana with it.",
            Self::PaneShadow => "A flat edge under each pane of a split.",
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
            Self::ControlV => ["Paste", "To the program"],
            // `drag_select` is true for Drag, so Drag is the `true` label.
            Self::StartSelection => ["Double tap", "Drag"],
            Self::Copy => ["Manual", "On selection"],
            Self::TypingPulse => ["Off", "On"],
            Self::AfterCopy => ["Keep", "Clear"],
            Self::ClipboardReads => ["Never", "Allow"],
            Self::Return => ["Tap", "Automatic"],
            Self::IdleShell => ["At once", "Ask first"],
            Self::Pictures => ["Off", "On"],
            Self::KeyHints => ["Off", "On"],
            Self::PrefixRepeat => ["One key", "Repeat"],
            Self::VimMoves => ["Herdr", "Vim"],
            Self::ControlJ => ["Terminal", "Input method"],
            Self::PaneShadow => ["Off", "On"],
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
            Self::ControlV => values.control_v_program,
            Self::StartSelection => values.drag_select,
            Self::Copy => values.copy_on_select,
            Self::TypingPulse => values.typing_pulse,
            Self::AfterCopy => values.clear_after_copy,
            Self::ClipboardReads => values.clipboard_reads,
            Self::Return => values.reconnect_automatic,
            Self::IdleShell => values.ask_idle_shell,
            Self::Pictures => values.pictures,
            Self::KeyHints => values.key_hints,
            Self::PrefixRepeat => values.prefix_repeat,
            Self::VimMoves => values.vim_moves,
            Self::ControlJ => values.control_j_ime,
            Self::PaneShadow => values.pane_shadow,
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
            Self::ControlV => values.control_v_program = value,
            Self::StartSelection => values.drag_select = value,
            Self::Copy => values.copy_on_select = value,
            Self::TypingPulse => values.typing_pulse = value,
            Self::AfterCopy => values.clear_after_copy = value,
            Self::ClipboardReads => values.clipboard_reads = value,
            Self::Return => values.reconnect_automatic = value,
            Self::IdleShell => values.ask_idle_shell = value,
            Self::Pictures => values.pictures = value,
            Self::KeyHints => values.key_hints = value,
            Self::PrefixRepeat => values.prefix_repeat = value,
            Self::VimMoves => values.vim_moves = value,
            Self::ControlJ => values.control_j_ime = value,
            Self::PaneShadow => values.pane_shadow = value,
            Self::CursorBlink => values.terminal_look.cursor_blink = value,
            Self::TerminalText => values.terminal_look.text_hidden = value,
            Self::PageKeys => values.feel.page_keys_scroll = value,
            Self::OpenSidebar => values.sidebar_look.opens_over = value,
            Self::WorkingAgents => values.sidebar_look.working_turns = value,
            Self::TerminalTap => values.feel.tap_hides_keyboard = value,
        }
    }
}
